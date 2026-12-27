use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};

pub struct ModelServer {
    url: String,
    requests: Arc<Mutex<Vec<Value>>>,
}

impl ModelServer {
    pub fn new(replies: Vec<Value>) -> Self {
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        socket.set_nonblocking(true).unwrap();
        let url = format!("http://{}/v1", socket.local_addr().unwrap());
        let listener = TcpListener::from_std(socket).unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let log = requests.clone();
        tokio::spawn(async move {
            for reply in replies {
                let (stream, _) = listener.accept().await.unwrap();
                let mut stream = BufReader::new(stream);
                let mut headers = String::new();
                while !headers.ends_with("\r\n\r\n") {
                    assert_ne!(stream.read_line(&mut headers).await.unwrap(), 0);
                }
                let length = headers
                    .lines()
                    .find_map(|line| {
                        let (key, value) = line.split_once(':')?;
                        key.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().unwrap())
                    })
                    .unwrap();
                let mut body = vec![0; length];
                stream.read_exact(&mut body).await.unwrap();
                log.lock()
                    .unwrap()
                    .push(serde_json::from_slice(&body).unwrap());
                let (status, response) = if reply.is_null() {
                    (
                        "503 Service Unavailable",
                        json!({"error":"private model diagnostics"}),
                    )
                } else if reply == 429 {
                    ("429 Too Many Requests", json!({"error":"rate limited"}))
                } else if reply.get("b64_json").is_some() {
                    assert!(headers.starts_with("POST /v1/images/generations "));
                    ("200 OK", json!({"data":[reply]}))
                } else {
                    assert!(headers.starts_with("POST /v1/chat/completions "));
                    (
                        "200 OK",
                        json!({"choices":[{"message":{"content":reply.to_string()},"finish_reason":"stop"}],
                        "usage":{"prompt_tokens":12,"completion_tokens":8,"completion_tokens_details":{"reasoning_tokens":3}}}),
                    )
                };
                let body = response.to_string();
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(response.as_bytes()).await.unwrap();
            }
        });
        Self { url, requests }
    }

    pub fn requests(&self) -> Vec<Value> {
        self.requests.lock().unwrap().clone()
    }

    pub fn env(&self) -> Vec<(&str, &str)> {
        vec![
            ("LLM_PROFILE", "ollama"),
            ("LLM_MODEL", "test"),
            ("LLM_API_KEY", ""),
            ("LLM_BASE_URL", &self.url),
            ("COMPANY_GENERATION_ENABLED", "true"),
            (
                "JOB_MODELS",
                r#"{"diagram":{"provider":"ollama","model":"image"}}"#,
            ),
        ]
    }
}
