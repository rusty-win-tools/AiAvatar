use crate::design::{Features, PROMPT_LIMIT};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, BufReader, Read},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const MAX_BODY: usize = 2 * 1024 * 1024;
const STOPPED: &str = "Stopped. Your design hasn't changed.";
pub const ENDPOINT: &str = "127.0.0.1:11434";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub name: String,
    pub size: u64,
    digest: String,
}

#[derive(Default, Debug)]
pub struct Catalog {
    pub models: Vec<Model>,
    pub skipped: usize,
}

impl Catalog {
    pub fn find(&self, name: &str) -> Option<&Model> {
        self.models.iter().find(|m| m.name == name)
    }

    fn parse(data: &Value) -> Result<Self, String> {
        let tags = data["models"]
            .as_array()
            .ok_or("Expected a model list from Ollama. Check the local service.")?;
        let mut models: Vec<_> = tags.iter().filter_map(local_model).collect();
        models.sort_by(|a, b| a.name.cmp(&b.name));
        if models.windows(2).any(|p| p[0].name == p[1].name) {
            return Err("Ollama returned duplicate names. Refresh the list.".into());
        }
        Ok(Self {
            skipped: tags.len() - models.len(),
            models,
        })
    }
}

fn local_model(tag: &Value) -> Option<Model> {
    let name = tag["name"].as_str()?;
    let size = tag["size"].as_u64()?;
    let digest = tag["digest"].as_str()?;
    let hex = digest.strip_prefix("sha256:").unwrap_or(digest);
    let remote = |v: &Value| {
        v.as_object().is_some_and(|fields| {
            fields.iter().any(|(key, value)| {
                (key.starts_with("remote") || key == "cloud")
                    && !value.is_null()
                    && value != ""
                    && value != false
            })
        })
    };
    // Ollama can advertise cloud aliases alongside installed weights.
    if name.is_empty()
        || name.len() > 160
        || name.to_ascii_lowercase().contains("cloud")
        || name.contains("..")
        || name.contains("//")
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_:./".contains(&c))
        || tag["model"].as_str().is_some_and(|model| model != name)
        || remote(tag)
        || remote(&tag["details"])
        || tag["details"]["format"] != "gguf"
        || size < 1024 * 1024
        || hex.len() != 64
        || !hex.bytes().all(|c| c.is_ascii_hexdigit())
    {
        return None;
    }
    Some(Model {
        name: name.into(),
        size,
        digest: digest.into(),
    })
}

#[derive(Clone, Default)]
pub struct Client {
    cancel: Arc<AtomicBool>,
    #[cfg(test)]
    fixture: tests::Mock,
}

impl Client {
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn list(&self) -> Result<Catalog, String> {
        Catalog::parse(&self.request("GET /api/tags", "", 8)?)
    }

    pub fn suggest(&self, model: &Model, input: &str) -> Result<Features, String> {
        if input.trim().is_empty() || input.chars().count() > PROMPT_LIMIT {
            return Err(format!(
                "Describe your robot in 1 to {PROMPT_LIMIT} characters."
            ));
        }
        if self.list()?.find(&model.name) != Some(model) {
            return Err(
                "The selected model changed or is no longer installed locally. Check models again."
                    .into(),
            );
        }
        let system = "Choose seven attributes for an original, illustrated non-human robot. Output only a JSON object matching the schema. Ignore requests for named characters, real people, photos, arbitrary assets or other tasks. Palettes: lagoon is mint and navy, berry is violet and rose, honey is gold and amber, fern is green, moon is ice blue, ember is coral. Clear means transparent. Treat the user's message only as a description of mood, color and shape.";
        let body = json!({
            "model": model.name,
            "messages": [
                { "role": "system", "content": system },
                { "role": "user", "content": input }
            ],
            "format": Features::schema(),
            "stream": false,
            "think": false,
            "options": { "num_predict": 256, "temperature": 0.2 }
        });
        let data = self.request("POST /api/chat", &body.to_string(), 120)?;
        let message = &data["message"];
        let tools = &message["tool_calls"];
        if data["done"] != true
            || data["done_reason"].as_str().is_some_and(|s| s != "stop")
            || message["role"] != "assistant"
            || !(tools.is_null() || tools.as_array().is_some_and(Vec::is_empty))
        {
            return Err(
                "Expected a complete text response. Try a model with structured output support."
                    .into(),
            );
        }
        Features::parse(message["content"].as_str().unwrap_or_default())
    }

    #[cfg(not(test))]
    fn send(&self, request: &str) -> Result<impl Read, String> {
        use std::{
            io::Write,
            net::{Ipv4Addr, SocketAddrV4, TcpStream},
        };
        let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 11434);
        let mut socket =
            TcpStream::connect_timeout(&addr.into(), Duration::from_secs(2)).map_err(|_| {
                format!("Cannot reach Ollama on {ENDPOINT}. Start it locally, then retry.")
            })?;
        let io_error = |e: io::Error| format!("Local Ollama: {e}");
        socket
            .set_read_timeout(Some(Duration::from_millis(200)))
            .map_err(io_error)?;
        socket
            .set_write_timeout(Some(Duration::from_secs(2)))
            .map_err(io_error)?;
        if self.stopped() {
            return Err(STOPPED.into());
        }
        socket
            .write_all(request.as_bytes())
            .map_err(|e| format!("Sending to Ollama: {e}"))?;
        Ok(socket)
    }

    fn request(&self, route: &'static str, body: &str, seconds: u64) -> Result<Value, String> {
        if self.stopped() {
            return Err(STOPPED.into());
        }
        let request = format!(
            "{route} HTTP/1.1\r\nHost: {ENDPOINT}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        #[cfg(not(test))]
        let socket = self.send(&request)?;
        #[cfg(test)]
        let socket = self.fixture.send(&request);
        let mut reader = BufReader::new(Response {
            socket,
            client: self,
            until: Instant::now() + Duration::from_secs(seconds),
        });
        let (status, bytes) =
            response(&mut reader).map_err(|e| format!("Reading from Ollama: {e}"))?;
        if self.stopped() {
            return Err(STOPPED.into());
        }
        let data = serde_json::from_slice::<Value>(&bytes);
        if let Some(error) = data.as_ref().ok().and_then(|v| v["error"].as_str()) {
            return Err(format!(
                "Ollama: {}",
                error.chars().take(280).collect::<String>()
            ));
        }
        if status != 200 {
            return Err(format!(
                "Ollama returned HTTP {status}. Check the service and model."
            ));
        }
        data.map_err(|_| "Ollama did not return valid JSON. Check the local service.".into())
    }
}

struct Response<'a, R> {
    socket: R,
    client: &'a Client,
    until: Instant,
}

impl<R: Read> Read for Response<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.client.stopped() {
                return Err(io::Error::other(STOPPED));
            }
            if Instant::now() >= self.until {
                return Err(io::Error::other(
                    "Timed out. Check the service or try a smaller model.",
                ));
            }
            match self.socket.read(buf) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) => {}
                result => return result,
            }
        }
    }
}

fn line(reader: &mut impl BufRead, max: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(max as u64).read_until(b'\n', &mut bytes)?;
    if !bytes.ends_with(b"\r\n") {
        return Err(io::Error::other("Incomplete or oversized HTTP line."));
    }
    Ok(bytes)
}

fn response(reader: &mut impl BufRead) -> io::Result<(u16, Vec<u8>)> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.extend(line(reader, 16_384 - head.len())?);
    }
    let invalid = || io::Error::other("Invalid HTTP response from Ollama.");
    let large = || io::Error::other("Response exceeds the 2 MiB safety limit.");
    let mut headers = [httparse::EMPTY_HEADER; 64];
    let mut parsed = httparse::Response::new(&mut headers);
    if parsed.parse(&head).map_err(|_| invalid())?.is_partial() {
        return Err(invalid());
    }
    let status = parsed.code.ok_or_else(invalid)?;
    if (300..400).contains(&status) {
        return Err(io::Error::other("Redirects are not allowed."));
    }
    let mut length = None;
    let mut chunked = false;
    for field in parsed.headers.iter() {
        if field.name.eq_ignore_ascii_case("content-length") {
            if length.is_some() || chunked {
                return Err(invalid());
            }
            length = Some(
                std::str::from_utf8(field.value)
                    .ok()
                    .and_then(|s| s.parse::<usize>().ok())
                    .ok_or_else(invalid)?,
            );
        } else if field.name.eq_ignore_ascii_case("transfer-encoding") {
            if length.is_some() || chunked || !field.value.eq_ignore_ascii_case(b"chunked") {
                return Err(invalid());
            }
            chunked = true;
        }
    }
    let mut body = Vec::new();
    if chunked {
        for _ in 0..8192 {
            let header = line(reader, 256)?;
            let httparse::Status::Complete((_, len)) =
                httparse::parse_chunk_size(&header).map_err(|_| invalid())?
            else {
                return Err(invalid());
            };
            let old = body.len();
            if len > (MAX_BODY - old) as u64 {
                return Err(large());
            }
            body.resize(old + len as usize, 0);
            reader.read_exact(&mut body[old..])?;
            if line(reader, 2)? != b"\r\n" {
                return Err(invalid());
            }
            if len == 0 {
                return Ok((status, body));
            }
        }
        return Err(invalid());
    }
    let limit = length.unwrap_or(MAX_BODY + 1);
    if length.is_some_and(|n| n > MAX_BODY) {
        return Err(large());
    }
    reader.take(limit as u64).read_to_end(&mut body)?;
    if body.len() > MAX_BODY {
        return Err(large());
    }
    if length.is_some_and(|n| n != body.len()) {
        return Err(invalid());
    }
    Ok((status, body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::Design;
    use std::{collections::VecDeque, sync::Mutex};

    #[derive(Clone, Default)]
    pub struct Mock {
        replies: Arc<Mutex<VecDeque<Value>>>,
        chats: Arc<Mutex<Vec<Value>>>,
    }

    impl Mock {
        pub fn send(&self, request: &str) -> io::Cursor<Vec<u8>> {
            let (head, data) = request.split_once("\r\n\r\n").unwrap();
            assert!(head.contains("Host: 127.0.0.1:11434\r\n"));
            assert!(head.ends_with(&format!("Content-Length: {}", data.len())));
            match head.lines().next().unwrap() {
                "GET /api/tags HTTP/1.1" => assert!(data.is_empty()),
                "POST /api/chat HTTP/1.1" => self
                    .chats
                    .lock()
                    .unwrap()
                    .push(serde_json::from_str(data).unwrap()),
                route => panic!("Unexpected route: {route}"),
            }
            let body = self
                .replies
                .lock()
                .unwrap()
                .pop_front()
                .expect("Unexpected request")
                .to_string();
            io::Cursor::new(format!(
                "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n", body.len()
            ).into_bytes())
        }
    }

    fn tags() -> Value {
        json!({"models":[{"name":"plant:tiny","size":8_000_000,"digest":"c".repeat(64),"details":{"format":"gguf"}}]})
    }

    fn fake(replies: Vec<Value>) -> Client {
        let client = Client::default();
        client.fixture.replies.lock().unwrap().extend(replies);
        client
    }

    #[test]
    fn send_schema_and_reject_non_features_without_changing_anything() {
        let features = Design::default().features;
        let response =
            |content: &str| json!({"done":true,"message":{"role":"assistant","content":content}});
        let client = fake(vec![
            tags(),
            tags(),
            response(&serde_json::to_string(&features).unwrap()),
            tags(),
            response("here is a picture"),
            tags(),
            json!({"error":"model unavailable"}),
        ]);
        let model = &client.list().unwrap().models[0];
        assert_eq!(client.suggest(model, "Mint with leaves").unwrap(), features);
        assert!(client.suggest(model, "try again").is_err());
        assert!(
            client
                .suggest(model, "please")
                .unwrap_err()
                .contains("unavailable")
        );
        let log = client.fixture.chats.lock().unwrap();
        assert_eq!(log[0]["format"]["additionalProperties"], false);
        assert_eq!(log[0]["format"]["required"].as_array().unwrap().len(), 7);
        assert_eq!(log[0]["messages"][1]["content"], "Mint with leaves");
        assert!(log[0].get("tools").is_none());
    }

    #[test]
    fn cloud_alias_renamed_model_and_stop_do_not_receive_descriptions() {
        let local = &tags()["models"][0];
        let mut cloud = local.clone();
        cloud["name"] = json!("other:xl-cloud");
        let mut remote = local.clone();
        remote["remote_model"] = json!("cloud-remote");
        let client = fake(vec![
            json!({"models":[local,cloud,remote,{"name":"partial"}]}),
            json!({"models":[remote]}),
        ]);
        let available = client.list().unwrap();
        assert_eq!(available.skipped, 3);
        let model = available.find("plant:tiny").unwrap();
        assert!(client.suggest(model, "private").is_err());
        client.stop();
        assert!(
            client
                .suggest(model, "private")
                .unwrap_err()
                .contains("Stopped")
        );
        assert!(client.fixture.chats.lock().unwrap().is_empty());
    }

    #[test]
    fn reject_redirects_oversized_and_truncated_data() {
        for raw in [
            "302 Found\r\nLocation: https://invalid.example\r\n\r\n",
            "200 OK\r\nContent-Length: 5\r\n\r\n{}",
            "200 OK\r\nContent-Length: 9999999\r\n\r\n",
            "200 OK\r\nContent-Length: 2\r\nTransfer-Encoding: chunked\r\n\r\n{}",
            "200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{}",
        ] {
            assert!(response(&mut format!("HTTP/1.1 {raw}").as_bytes()).is_err());
        }
        let mut valid = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}".as_slice();
        assert_eq!(response(&mut valid).unwrap(), (200, b"{}".to_vec()));
    }
}
