use crate::Issue;
use anyhow::{ensure, Context, Result};
use lineark_sdk::{
    generated::{
        inputs::{
            CommentCreateInput, EntityIdentifierIDComparator, IssueFilter, IssueUpdateInput,
            NullableProjectFilter, StringComparator, WorkflowStateFilter,
        },
        types,
    },
    Client, Connection, Endpoints, GraphQLFields,
};
use serde::Deserialize;
use std::time::Duration;

pub struct LinearClient {
    client: Client,
    project_id: String,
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
}

#[derive(Deserialize, GraphQLFields)]
#[graphql(full_type = types::Project)]
struct Project {
    id: String,
}

#[derive(Deserialize, GraphQLFields)]
#[graphql(full_type = types::Team)]
struct Team {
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
    fn prepare(self, project: &str) -> Result<Option<(Issue, String)>> {
        if self.state.name != "Todo"
            || self.project.as_ref().map(|p| p.id.as_str()) != Some(project)
        {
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
            },
            target.id,
        )))
    }
}

impl LinearClient {
    pub fn new(token: String, project_id: String, endpoint: Option<&str>) -> Result<Self> {
        let mut client = Client::from_token(token)?.with_timeout(Duration::from_secs(60));
        if let Some(url) = endpoint {
            let url = url.trim_end_matches('/');
            client = client.with_endpoints(Endpoints::from_api_base(
                url.strip_suffix("/graphql").unwrap_or(url),
            )?);
        }
        Ok(Self { client, project_id })
    }

    pub async fn claim_next(&self) -> Result<Option<Issue>> {
        let filter = IssueFilter {
            project: Box::new(NullableProjectFilter {
                id: EntityIdentifierIDComparator {
                    eq: self.project_id.clone().into(),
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
        };
        let page = self
            .client
            .issues::<Candidate>()
            .filter(filter)
            .first(1)
            .await?;
        let Some(candidate) = page.nodes.into_iter().next() else {
            return Ok(None);
        };
        let Some((issue, state_id)) = candidate.prepare(&self.project_id)? else {
            return Ok(None);
        };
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
        Ok(Some(issue))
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
            project: Some(Project { id: "p".into() }),
            state: State {
                id: "todo".into(),
                name: "Todo".into(),
            },
            team: Team {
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
        let (issue, target) = sample().prepare("p")?.unwrap();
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
    fn ignores_other_projects_and_non_todo() -> Result<()> {
        assert!(sample().prepare("other")?.is_none());
        for name in ["Backlog", "In Progress"] {
            let mut candidate = sample();
            candidate.state.name = name.into();
            assert!(candidate.prepare("p")?.is_none());
        }
        Ok(())
    }
    #[test]
    fn rejects_missing_target() {
        let mut candidate = sample();
        candidate.team.states.nodes.clear();
        assert!(candidate.prepare("p").is_err());
    }
}
