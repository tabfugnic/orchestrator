use lineark_sdk::generated::scalars::JSON;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;
use std::thread;

pub enum Claim {
    Rejected,
    WrongState,
    Confirmed,
}

pub struct Linear {
    pub states: [&'static str; 5],
    pub comments: Vec<JSON>,
    pub claim: Claim,
}

impl Linear {
    pub fn new() -> Self {
        Self {
            states: ["Todo", "Todo", "Todo", "Backlog", "Todo"],
            comments: Vec::new(),
            claim: Claim::Rejected,
        }
    }

    fn respond(&mut self, request: JSON) -> String {
        let query = request["query"].as_str().unwrap();
        let vars = &request["variables"];
        if query.contains("commentCreate") {
            self.comments.push(vars["input"].clone());
            return r#"{"commentCreate":{"success":true,"comment":{"id":"posted"}}}"#.into();
        }
        if query.contains("issueUpdate") {
            let id = vars["id"].as_str().unwrap().parse::<usize>().unwrap();
            let state = &mut self.states[id - 1];
            assert_eq!(vars["input"]["stateId"], "started");
            assert_eq!(*state, "Todo");
            let success = !matches!(self.claim, Claim::Rejected);
            let state_id = if matches!(self.claim, Claim::Confirmed) {
                *state = "In Progress";
                "started"
            } else {
                "todo"
            };
            return format!(
                r#"{{"issueUpdate":{{"success":{success},"issue":{{"id":"{id}","state":{{"id":"{state_id}","name":"{state}"}}}}}}}}"#
            );
        }

        let filter = &vars["filter"];
        assert_eq!(vars["first"], 1);
        assert!(filter.get("project").is_none());
        let team = filter["team"]["id"]["eq"].as_str().unwrap();
        assert_eq!(team, "test-team");
        assert_eq!(filter["state"]["name"]["eq"], "Todo");
        let projects = ["alpha", "beta", "", "", "alpha"];
        let mut node = String::new();
        for (i, state) in self.states.iter().enumerate() {
            let issue_team = if i == 4 { "other-team" } else { "test-team" };
            if issue_team != team || *state != "Todo" {
                continue;
            }
            let id = i + 1;
            let project = match projects[i] {
                "" => "null".to_owned(),
                name => format!(r#"{{"id":"{name}"}}"#),
            };
            node = format!(
                r#"{{
                "id":"{id}", "identifier":"TEST-{id}", "title":"Sample",
                "description":"Follow the instructions", "url":"https://linear.app/test/{id}",
                "project":{project}, "state":{{"id":"todo","name":"Todo"}},
                "team":{{"id":"{team}","states":{{"nodes":[{{"id":"started","name":"In Progress"}}]}}}}
            }}"#
            );
            break;
        }
        format!(r#"{{"issues":{{"nodes":[{node}]}}}}"#)
    }

    fn serve(&mut self, listener: TcpListener) {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(&stream);
            let mut lines = reader.by_ref().lines();
            // An empty connection wakes the server when the worker exits.
            let Some(first) = lines.next() else { return };
            assert!(first.unwrap().starts_with("POST /graphql "));
            let mut length = None;
            let mut authorized = false;
            for line in lines {
                let line = line.unwrap();
                if line.is_empty() {
                    break;
                }
                let (name, value) = line.split_once(':').unwrap();
                match name.to_ascii_lowercase().as_str() {
                    "authorization" => authorized = value.trim() == "test-key",
                    "content-length" => length = Some(value.trim().parse::<usize>().unwrap()),
                    _ => {}
                }
            }
            assert!(authorized);
            let mut body = vec![0; length.unwrap()];
            reader.read_exact(&mut body).unwrap();
            let data = self.respond(String::from_utf8(body).unwrap().parse().unwrap());
            let response = format!(r#"{{"data":{data}}}"#);
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{response}", response.len()).unwrap();
        }
    }

    pub fn poll(&mut self, worker: &mut Command, expected: i32) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let output = thread::scope(|scope| {
            scope.spawn(|| self.serve(listener));
            let output = worker
                .env("LINEAR_ENDPOINT", format!("http://{addr}/graphql"))
                .output();
            drop(TcpStream::connect(addr));
            output.unwrap()
        });
        assert_eq!(
            output.status.code(),
            Some(expected),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
