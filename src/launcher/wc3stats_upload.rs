//! Optional upload of your match replays to wc3stats.com (`POST /upload`,
//! multipart/form-data). wc3stats then shows the game, its chat log and stats on its
//! public site. Runs on a background thread; results are polled by the launcher.
//!
//! Same request as wc3stats' own Auto Uploader 1.6.3 (`lib/util.js`): one replay per
//! request, form field `replay`, `POST https://api.wc3stats.com/upload?auto=true`,
//! success when the JSON answer has `code` 200. Several replays are sent one after
//! another (their upload queue does the same), never in parallel.
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    time::Duration,
};

pub const UPLOAD_URL: &str = "https://api.wc3stats.com/upload?auto=true";
/// Replays above this are refused locally (normal ones are well under 5 MB).
const MAX_REPLAY: u64 = 50 * 1024 * 1024;
const ANSWER_LIMIT: u64 = 8 * 1024 * 1024;

/// One finished upload: (replay key for History, file name, wc3stats replay id or error).
pub type Done = (String, String, Result<Option<u64>, String>);

/// Uploads run one at a time on a single background thread, in the order queued.
pub struct Uploads {
    jobs: Option<Sender<(String, PathBuf)>>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    running: usize,
}

impl Default for Uploads {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self { jobs: None, tx, rx, running: 0 }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| "replay".to_owned(), |n| n.to_string_lossy().into_owned())
}

impl std::fmt::Debug for Uploads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Uploads({} running)", self.running)
    }
}

impl Uploads {
    pub fn busy(&self) -> bool {
        self.running > 0
    }

    /// Queues `path` for upload; `key` identifies the replay in History.
    pub fn start(&mut self, key: String, path: PathBuf) {
        self.running += 1;
        if self.jobs.is_none() {
            let (jobs, queue) = mpsc::channel::<(String, PathBuf)>();
            let tx = self.tx.clone();
            let spawned = std::thread::Builder::new()
                .name("ghost-wc3stats-upload".into())
                .spawn(move || {
                    for (key, path) in queue {
                        let _ = tx.send((key, file_name(&path), upload(&path)));
                    }
                });
            if spawned.is_ok() {
                self.jobs = Some(jobs);
            }
        }
        let job = (key, path);
        let failed = match &self.jobs {
            Some(jobs) => jobs.send(job).err().map(|e| e.0),
            None => Some(job),
        };
        if let Some((key, path)) = failed {
            self.jobs = None;
            let _ = self.tx.send((key, file_name(&path), Err("The upload could not be started.".into())));
        }
    }

    pub fn poll(&mut self) -> Option<Done> {
        let done = self.rx.try_recv().ok()?;
        self.running = self.running.saturating_sub(1);
        Some(done)
    }
}

/// `multipart/form-data` body with one file part.
pub fn multipart(boundary: &str, field: &str, file_name: &str, bytes: &[u8]) -> Vec<u8> {
    // Quotes and line breaks cannot appear inside the header value.
    let safe: String = file_name
        .chars()
        .map(|c| if c == '"' || c == '\\' || c.is_control() { '_' } else { c })
        .collect();
    let mut body = Vec::with_capacity(bytes.len() + 256);
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(
        format!("Content-Disposition: form-data; name=\"{field}\"; filename=\"{safe}\"\r\n").as_bytes(),
    );
    body.extend_from_slice(b"Content-Type: application/octet-stream\r\n\r\n");
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

/// The wc3stats answer: Ok(replay id if given) or the server's reason.
pub fn read_answer(code: u16, bytes: &[u8]) -> Result<Option<u64>, String> {
    let value: serde_json::Value = serde_json::from_slice(bytes).unwrap_or_default();
    // Their uploader checks the JSON `code`; fall back to `status` and the HTTP code.
    let status = value["status"].as_str().unwrap_or("");
    let ok = (200..300).contains(&code)
        && value["code"].as_u64().is_none_or(|c| c == 200)
        && (status.is_empty() || status.eq_ignore_ascii_case("ok"));
    if ok {
        let id = value["body"]["id"].as_u64().or_else(|| value["body"]["replayId"].as_u64());
        return Ok(id);
    }
    // FAIL answers usually carry a message in body or message.
    let reason = [&value["body"], &value["message"], &value["error"]]
        .into_iter()
        .find_map(|v| v.as_str().map(str::trim).filter(|s| !s.is_empty()))
        .map(|s| s.chars().take(200).collect::<String>());
    Err(match reason {
        Some(reason) => format!("wc3stats refused the replay (HTTP {code}): {reason}"),
        None => format!("wc3stats refused the replay (HTTP {code})."),
    })
}

fn upload(path: &Path) -> Result<Option<u64>, String> {
    let size = std::fs::metadata(path).map_err(|e| format!("The replay could not be opened: {e}"))?.len();
    if size == 0 || size > MAX_REPLAY {
        return Err("The replay file has an unexpected size; not uploaded.".into());
    }
    let bytes = std::fs::read(path).map_err(|e| format!("The replay could not be read: {e}"))?;
    let name = path.file_name().map_or_else(|| "replay.w3g".into(), |n| n.to_string_lossy().into_owned());
    let boundary = format!("----GHostReforged{:016x}", size ^ 0x5eed_c0de_1234_5678);
    let body = multipart(&boundary, "replay", &name, &bytes);
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(10))
        .timeout_read(Duration::from_secs(90))
        .timeout_write(Duration::from_secs(90))
        .user_agent(concat!("GHost-Reforged/", env!("CARGO_PKG_VERSION")))
        .build();
    let response = agent
        .post(UPLOAD_URL)
        .set("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
        .set("Accept", "application/json")
        .send_bytes(&body);
    let (code, response) = match response {
        Ok(response) => (response.status(), response),
        Err(ureq::Error::Status(code, response)) => (code, response),
        Err(ureq::Error::Transport(_)) => return Err("wc3stats.com could not be reached.".into()),
    };
    let mut answer = Vec::new();
    let _ = response.into_reader().take(ANSWER_LIMIT).read_to_end(&mut answer);
    read_answer(code, &answer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_a_multipart_body_with_one_file() {
        let body = multipart("B", "replay", "Last\"Replay\n.w3g", b"\x00\x01W3G");
        let text = String::from_utf8_lossy(&body);
        assert!(text.starts_with("--B\r\nContent-Disposition: form-data; name=\"replay\"; filename=\"Last_Replay_.w3g\"\r\n"));
        assert!(UPLOAD_URL.ends_with("/upload?auto=true"));
        assert!(text.contains("Content-Type: application/octet-stream\r\n\r\n"));
        assert!(body.windows(5).any(|w| w == b"\x00\x01W3G"));
        assert!(text.ends_with("\r\n--B--\r\n"));
    }

    #[test]
    fn reads_success_and_failure_answers() {
        assert_eq!(read_answer(200, br#"{"status":"OK","code":200,"body":{"id":91584}}"#), Ok(Some(91584)));
        assert_eq!(read_answer(200, br#"{"status":"OK","body":{}}"#), Ok(None));
        let refused = read_answer(400, br#"{"status":"FAIL","code":400,"body":"Invalid replay."}"#).unwrap_err();
        assert!(refused.contains("HTTP 400") && refused.contains("Invalid replay."));
        assert!(read_answer(200, br#"{"status":"FAIL","message":"Duplicate"}"#).unwrap_err().contains("Duplicate"));
        assert!(read_answer(502, b"<html>bad gateway</html>").unwrap_err().contains("HTTP 502"));
        // HTTP 200 but the JSON code says otherwise (what their uploader checks).
        assert!(read_answer(200, br#"{"status":"FAIL","code":422,"body":"Unsupported replay."}"#).is_err());
    }
}
