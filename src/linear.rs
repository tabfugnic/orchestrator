use crate::Issue;
use anyhow::{ensure, Context, Result};
use lineark_sdk::{
    generated::{
        inputs::{
            CommentCreateInput, IDComparator, IssueFilter, IssueUpdateInput, StringComparator,
            TeamFilter, WorkflowStateFilter,
        },
        types,
    },
    Client, Connection, Endpoints, GraphQLFields,
};
use serde::Deserialize;
use std::time::Duration;

pub struct LinearClient {
    client: Client,
    team_id: String,
}

#[derive(Deserialize, GraphQLFields)]
#[graphql(full_type = types::Issue)]
struct Candidate {
    id: String,
    identifier: String,
    title: String,
    url: String,
    description: Option<String>,
    #[graphql(nested)]
    project: Option<Project>,
    #[graphql(nested)]
    state: State,
    #[graphql(nested)]
    team: Team,
    #[serde(rename = "inverseRelations")]
    #[graphql(nested)]
    inverse_relations: Option<Relations>,
}

#[derive(Deserialize, GraphQLFields)]
#[graphql(full_type = types::IssueRelationConnection)]
struct Relations {
    #[graphql(nested)]
    nodes: Option<Vec<Relation>>,
    #[serde(rename = "pageInfo")]
    #[graphql(nested)]
    page_info: Option<types::PageInfo>,
}

#[derive(Deserialize, GraphQLFields)]
#[graphql(full_type = types::IssueRelation)]
struct Relation {
    r#type: Option<String>,
    #[graphql(nested)]
    issue: Option<Prerequisite>,
}

#[derive(Deserialize, GraphQLFields)]
#[graphql(full_type = types::Issue)]
struct Prerequisite {
    #[graphql(nested)]
    state: Option<Status>,
}

#[derive(Deserialize, GraphQLFields)]
#[graphql(full_type = types::WorkflowState)]
struct Status {
    r#type: Option<String>,
}

#[derive(Deserialize, GraphQLFields)]
#[graphql(full_type = types::Project)]
struct Project {
    name: Option<String>,
    description: Option<String>,
    content: Option<String>,
}

#[derive(Deserialize, GraphQLFields)]
#[graphql(full_type = types::Team)]
struct Team {
    id: String,
    #[graphql(nested)]
    states: Connection<State>,
}

#[derive(Deserialize, GraphQLFields)]
#[graphql(full_type = types::WorkflowState)]
struct State {
    id: String,
    name: String,
}

#[derive(Deserialize, GraphQLFields)]
#[graphql(full_type = types::Issue)]
struct Updated {
    id: String,
    #[graphql(nested)]
    state: State,
}

#[derive(Deserialize, GraphQLFields)]
#[graphql(full_type = types::Comment)]
struct CreatedComment {
    id: String,
}

impl Candidate {
    fn blocked(&self) -> Result<bool> {
        let links = self
            .inverse_relations
            .as_ref()
            .context("missing incoming relationships")?;
        ensure!(
            links.page_info.as_ref().and_then(|p| p.has_next_page) == Some(false),
            "Linear did not return a complete list of incoming relationships"
        );
        for link in links.nodes.as_ref().context("missing relationship list")? {
            match link.r#type.as_deref() {
                Some("related" | "duplicate" | "similar") => continue,
                Some("blocks") => {}
                _ => anyhow::bail!("missing or unknown relationship type"),
            }
            let status = link
                .issue
                .as_ref()
                .and_then(|i| i.state.as_ref())
                .and_then(|s| s.r#type.as_deref())
                .filter(|s| !s.is_empty())
                .context("missing blocker status")?;
            if status != "completed" {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn prepare(self, team_id: &str) -> Result<Option<(Issue, String)>> {
        if self.state.name != "Todo" || self.team.id != team_id {
            return Ok(None);
        }
        let target = self
            .team
            .states
            .nodes
            .into_iter()
            .find(|s| s.name == "In Progress")
            .context("team needs an In Progress state")?;
        Ok(Some((
            Issue {
                id: self.id,
                identifier: self.identifier,
                title: self.title,
                url: self.url,
                description: self.description.unwrap_or_default(),
                project_context: self
                    .project
                    .map(|project| {
                        [project.name, project.description, project.content]
                            .into_iter()
                            .flatten()
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default(),
            },
            target.id,
        )))
    }
}

fn todo_filter(team_id: &str) -> IssueFilter {
    IssueFilter {
        team: Box::new(TeamFilter {
            id: IDComparator {
                eq: team_id.to_owned().into(),
                ..Default::default()
            }
            .into(),
            ..Default::default()
        })
        .into(),
        state: Box::new(WorkflowStateFilter {
            name: StringComparator {
                eq: String::from("Todo").into(),
                ..Default::default()
            }
            .into(),
            ..Default::default()
        })
        .into(),
        ..Default::default()
    }
}

impl LinearClient {
    pub fn new(token: String, team_id: String, endpoint: Option<&str>) -> Result<Self> {
        let mut client = Client::from_token(token)?.with_timeout(Duration::from_secs(60));
        if let Some(url) = endpoint {
            let url = url.trim_end_matches('/');
            client = client.with_endpoints(Endpoints::from_api_base(
                url.strip_suffix("/graphql").unwrap_or(url),
            )?);
        }
        Ok(Self { client, team_id })
    }

    pub async fn claim_next(&self) -> Result<Option<Issue>> {
        let mut pages = self
            .client
            .issues::<Candidate>()
            .filter(todo_filter(&self.team_id))
            .first(1)
            .pages();
        let mut skipped = false;
        while let Some(page) = pages.next().await {
            for candidate in page
                .context("Could not read Todo issues and blockers. Check Linear access and retry")?
                .nodes
            {
                match candidate.blocked() {
                    Ok(true) => continue,
                    Ok(false) => {}
                    Err(error) => {
                        eprintln!("{} skipped. {error}. Check incoming links and the worker's access to blockers in Linear.", candidate.identifier);
                        skipped = true;
                        continue;
                    }
                }
                if let Some((issue, state_id)) = candidate.prepare(&self.team_id)? {
                    return self.claim(issue, state_id).await.map(Some);
                }
            }
        }
        ensure!(
            !skipped,
            "Could not verify all blockers. Review the skipped issues above and retry."
        );
        Ok(None)
    }

    async fn claim(&self, issue: Issue, state_id: String) -> Result<Issue> {
        let input = IssueUpdateInput {
            state_id: state_id.clone().into(),
            ..Default::default()
        };
        let updated = self
            .client
            .issue_update::<Updated>(input, issue.id.clone())
            .await?;
        ensure!(
            updated.id == issue.id && updated.state.id == state_id,
            "claim failed for {}",
            issue.identifier
        );
        Ok(issue)
    }
    pub async fn comment(&self, issue_id: &str, body: &str) -> Result<()> {
        let input = CommentCreateInput {
            issue_id: issue_id.to_owned().into(),
            body: body.to_owned().into(),
            ..Default::default()
        };
        let comment = self.client.comment_create::<CreatedComment>(input).await?;
        ensure!(!comment.id.is_empty(), "missing Linear comment ID");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Candidate {
        Candidate {
            id: "id".into(),
            identifier: "T-1".into(),
            title: "task".into(),
            url: "link".into(),
            description: Some("details".into()),
            project: None,
            inverse_relations: None,
            state: State {
                id: "todo".into(),
                name: "Todo".into(),
            },
            team: Team {
                id: "team".into(),
                states: Connection {
                    nodes: vec![State {
                        id: "s".into(),
                        name: "In Progress".into(),
                    }],
                    ..Default::default()
                },
            },
        }
    }
    #[test]
    fn preserves_requirements() -> Result<()> {
        let (issue, target) = sample().prepare("team")?.unwrap();
        assert_eq!(target, "s");
        assert_eq!(
            (
                issue.identifier.as_str(),
                issue.url.as_str(),
                issue.title.as_str(),
                issue.description.as_str()
            ),
            ("T-1", "link", "task", "details")
        );
        Ok(())
    }
    #[test]
    fn ignores_other_teams_and_non_todo() -> Result<()> {
        assert!(sample().prepare("other")?.is_none());
        for name in ["Backlog", "In Progress"] {
            let mut candidate = sample();
            candidate.state.name = name.into();
            assert!(candidate.prepare("team")?.is_none());
        }
        Ok(())
    }
    #[test]
    fn rejects_missing_target() {
        let mut candidate = sample();
        candidate.team.states.nodes.clear();
        assert!(candidate.prepare("team").is_err());
    }
}
