use lineark_sdk::generated::scalars::JSON;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    time::Duration,
};

pub enum Claim {
    Rejected,
    WrongState,
    Confirmed,
}

pub struct Linear {
    pub claim: Claim,
    pub states: [&'static str; 5],
    pub comments: Vec<JSON>,
    pub links: [Vec<JSON>; 5],
}

impl Linear {
    pub fn new() -> Self {
        Self {
            claim: Claim::Rejected,
            states: ["Todo", "Todo", "Todo", "Backlog", "Todo"],
            comments: Vec::new(),
            links: Default::default(),
        }
    }

    pub fn respond(&mut self, mut stream: TcpStream) {
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let mut reader = BufReader::new(&stream);
        let mut lines = reader.by_ref().lines().map(Result::unwrap);
        assert_eq!(lines.next().unwrap(), "POST /graphql HTTP/1.1");
        let mut length = None;
        let mut authorized = false;
        for line in lines.take_while(|line| !line.is_empty()) {
            let (name, value) = line.split_once(':').unwrap();
            if name.eq_ignore_ascii_case("authorization") {
                assert_eq!(value.trim(), "test-key");
                authorized = true;
            }
            if name.eq_ignore_ascii_case("content-length") {
                length = Some(value.trim().parse().unwrap());
            }
        }
        assert!(authorized);
        let mut body = vec![0; length.unwrap()];
        reader.read_exact(&mut body).unwrap();
        let request = std::str::from_utf8(&body).unwrap().parse().unwrap();
        let data = self.handle(request);
        let mut response = JSON::Null;
        response["data"] = data;
        let response = response.to_string();
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}", response.len()).unwrap();
    }

    fn handle(&mut self, request: JSON) -> JSON {
        let mut data = JSON::Null;
        let query = request["query"].as_str().unwrap();
        let vars = &request["variables"];
        if query.contains("commentCreate") {
            self.comments.push(vars["input"].clone());
            data["commentCreate"]["success"] = true.into();
            data["commentCreate"]["comment"]["id"] = "posted".into();
            return data;
        }
        if query.contains("issueUpdate") {
            let id: usize = vars["id"].as_str().unwrap().parse().unwrap();
            assert_eq!(vars["input"]["stateId"], "started");
            let state = &mut self.states[id - 1];
            assert_eq!(*state, "Todo");
            let success = !matches!(self.claim, Claim::Rejected);
            let state_id = if matches!(self.claim, Claim::Confirmed) {
                *state = "In Progress";
                "started"
            } else {
                "todo"
            };
            let update = &mut data["issueUpdate"];
            update["success"] = success.into();
            update["issue"]["id"] = id.to_string().into();
            update["issue"]["state"]["id"] = state_id.into();
            update["issue"]["state"]["name"] = (*state).into();
            return data;
        }

        assert_eq!(vars["first"], 1);
        assert!(query.contains("inverseRelations"), "{query}");
        let after = vars["after"]
            .as_str()
            .map_or(0, |id| id.parse::<usize>().unwrap());
        let filter = &vars["filter"];
        assert!(filter.get("project").is_none());
        let team = &filter["team"]["id"]["eq"];
        assert_eq!(team, "test-team");
        assert_eq!(filter["state"]["name"]["eq"], "Todo");
        let issues = [
            ("test-team", Some("alpha")),
            ("test-team", Some("beta")),
            ("test-team", None),
            ("test-team", None),
            ("other-team", Some("alpha")),
        ];
        for (index, (owner, project)) in issues.into_iter().enumerate() {
            if index < after || team != owner || self.states[index] != "Todo" {
                continue;
            }
            let id = index + 1;
            let mut issue = JSON::Null;
            issue["id"] = id.to_string().into();
            issue["identifier"] = format!("TEST-{id}").into();
            issue["title"] = "Sample".into();
            issue["description"] = "Follow the instructions".into();
            issue["url"] = format!("https://linear.app/test/{id}").into();
            issue["project"] = JSON::Null;
            if let Some(project) = project {
                issue["project"]["id"] = project.into();
                issue["project"]["name"] = project.into();
                issue["project"]["description"] = "Welcome users".into();
                issue["project"]["content"] = "Keep greetings short".into();
            }
            issue["state"]["id"] = "todo".into();
            issue["state"]["name"] = "Todo".into();
            issue["team"]["id"] = owner.into();
            let mut started = JSON::Null;
            started["id"] = "started".into();
            started["name"] = "In Progress".into();
            issue["team"]["states"]["nodes"] = JSON::Array(vec![started]);
            issue["inverseRelations"]["nodes"] = JSON::Array(self.links[index].clone());
            issue["inverseRelations"]["pageInfo"]["hasNextPage"] = false.into();
            data["issues"]["pageInfo"]["hasNextPage"] = true.into();
            data["issues"]["pageInfo"]["endCursor"] = id.to_string().into();
            data["issues"]["nodes"] = JSON::Array(vec![issue]);
            return data;
        }
        data["issues"]["nodes"] = JSON::Array(Vec::new());
        data
    }
}
