use reqwest::{redirect::Policy, Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

const MAX_SYSTEM_STATS_BYTES: usize = 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Clone)]
pub(crate) struct ComfyApiClient {
    client: Client,
    api_root: Url,
    system_stats_url: Url,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ComfySystemStats {
    pub(crate) comfy_version: Option<String>,
    pub(crate) python_version: Option<String>,
    pub(crate) pytorch_version: Option<String>,
    pub(crate) devices: Vec<ComfyDevice>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ComfyDevice {
    pub(crate) name: String,
    #[serde(rename = "type")]
    pub(crate) device_type: String,
    pub(crate) index: u32,
    pub(crate) vram_total: u64,
    pub(crate) vram_free: u64,
}

#[derive(Deserialize)]
struct ComfyDevicePayload {
    name: String,
    #[serde(rename = "type")]
    device_type: String,
    index: u32,
    vram_total: u64,
    vram_free: u64,
}

#[derive(Deserialize)]
struct SystemStatsPayload {
    #[serde(default)]
    system: SystemInfoPayload,
    #[serde(default)]
    devices: Vec<ComfyDevicePayload>,
}

#[derive(Default, Deserialize)]
struct SystemInfoPayload {
    comfyui_version: Option<String>,
    python_version: Option<String>,
    pytorch_version: Option<String>,
}

impl ComfyApiClient {
    pub(crate) fn new(host: &str, port: u32) -> Result<Self, String> {
        let host = host.trim().to_ascii_lowercase();
        if !matches!(host.as_str(), "127.0.0.1" | "localhost" | "::1") {
            return Err("ComfyUI host must be a loopback address.".into());
        }
        let port = u16::try_from(port)
            .ok()
            .filter(|port| (1024..=u16::MAX).contains(port))
            .ok_or_else(|| "ComfyUI port must be between 1024 and 65535.".to_string())?;
        let formatted_host = if host.contains(':') {
            format!("[{host}]")
        } else {
            host
        };
        let system_stats_url = Url::parse(&format!("http://{formatted_host}:{port}/system_stats"))
            .map_err(|_| "ComfyUI address is invalid.".to_string())?;
        let api_root = Url::parse(&format!("http://{formatted_host}:{port}/"))
            .map_err(|_| "ComfyUI address is invalid.".to_string())?;
        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|error| format!("Could not initialize ComfyUI client: {error}"))?;

        Ok(Self {
            client,
            api_root,
            system_stats_url,
        })
    }

    pub(crate) fn websocket_url(&self, client_id: &str) -> Url {
        let mut url = self.api_root.clone();
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        let _ = url.set_scheme(scheme);
        url.set_path("/ws");
        url.query_pairs_mut().append_pair("clientId", client_id);
        url
    }

    fn endpoint(&self, path: &str) -> Result<Url, String> {
        let mut url = self.api_root.clone();
        url.set_path(path);
        Ok(url)
    }

    async fn read_limited_response(
        &self,
        mut response: reqwest::Response,
        limit: usize,
    ) -> Result<Vec<u8>, String> {
        if !response.status().is_success() {
            return Err(format!(
                "ComfyUI request failed with HTTP {}.",
                response.status()
            ));
        }
        if response
            .content_length()
            .is_some_and(|length| length > limit as u64)
        {
            return Err(format!("ComfyUI response exceeds the {limit} byte limit."));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| format!("Could not read ComfyUI response: {error}"))?
        {
            if body.len().saturating_add(chunk.len()) > limit {
                return Err(format!("ComfyUI response exceeds the {limit} byte limit."));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }

    async fn get_json(&self, path: &str) -> Result<Value, String> {
        let url = self.endpoint(path)?;
        let response = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|error| format!("Could not connect to ComfyUI: {error}"))?;
        let body = self
            .read_limited_response(response, MAX_SYSTEM_STATS_BYTES)
            .await?;
        serde_json::from_slice(&body)
            .map_err(|error| format!("ComfyUI returned invalid JSON: {error}"))
    }

    pub(crate) async fn get_samplers_and_schedulers(
        &self,
    ) -> Result<(Vec<String>, Vec<String>), String> {
        let info = self.get_json("/object_info/KSampler").await?;
        let required = info
            .get("KSampler")
            .and_then(|node| node.get("input"))
            .and_then(|input| input.get("required"));
        let read_values = |key: &str| {
            required
                .and_then(|required| required.get(key))
                .and_then(Value::as_array)
                .and_then(|values| values.first())
                .and_then(Value::as_array)
                .map(|values| {
                    values
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default()
        };
        Ok((read_values("sampler_name"), read_values("scheduler")))
    }

    pub(crate) async fn list_checkpoints(&self) -> Result<Vec<String>, String> {
        self.get_json("/models/checkpoints")
            .await?
            .as_array()
            .map(|models| {
                models
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .ok_or_else(|| "ComfyUI returned an invalid checkpoint list.".into())
    }

    pub(crate) async fn submit_prompt(
        &self,
        prompt: &Value,
        client_id: &str,
    ) -> Result<String, String> {
        let url = self.endpoint("/prompt")?;
        let response = self
            .client
            .post(url)
            .json(&serde_json::json!({
                "prompt": prompt,
                "client_id": client_id,
                "extra_data": { "preview_method": "latent2rgb" }
            }))
            .send()
            .await
            .map_err(|error| format!("Could not submit ComfyUI prompt: {error}"))?;
        let body = self
            .read_limited_response(response, MAX_SYSTEM_STATS_BYTES)
            .await?;
        let payload: Value = serde_json::from_slice(&body)
            .map_err(|error| format!("ComfyUI returned invalid prompt response: {error}"))?;
        payload
            .get("prompt_id")
            .and_then(Value::as_str)
            .filter(|prompt_id| {
                !prompt_id.is_empty()
                    && prompt_id.len() <= 128
                    && prompt_id
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            })
            .map(str::to_owned)
            .ok_or_else(|| "ComfyUI response did not contain a valid prompt ID.".into())
    }

    pub(crate) async fn interrupt_prompt(&self, prompt_id: &str) -> Result<(), String> {
        if prompt_id.is_empty()
            || prompt_id.len() > 128
            || !prompt_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err("ComfyUI prompt ID is invalid.".into());
        }
        let url = self.endpoint("/interrupt")?;
        let response = self
            .client
            .post(url)
            .json(&serde_json::json!({ "prompt_id": prompt_id }))
            .send()
            .await
            .map_err(|error| format!("Could not cancel ComfyUI prompt: {error}"))?;
        if !response.status().is_success() {
            return Err(format!(
                "ComfyUI cancellation failed with HTTP {}.",
                response.status()
            ));
        }
        Ok(())
    }

    pub(crate) async fn get_history(&self, prompt_id: &str) -> Result<Value, String> {
        if prompt_id.is_empty()
            || prompt_id.len() > 128
            || !prompt_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err("ComfyUI prompt ID is invalid.".into());
        }
        self.get_json(&format!("/history/{prompt_id}")).await
    }

    pub(crate) async fn fetch_output(
        &self,
        filename: &str,
        subfolder: &str,
        output_type: &str,
    ) -> Result<Vec<u8>, String> {
        if filename.is_empty()
            || filename.len() > 255
            || filename.contains(['/', '\\', ':'])
            || filename == "."
            || filename == ".."
            || subfolder.len() > 512
            || subfolder.starts_with(['/', '\\'])
            || subfolder.contains(':')
            || subfolder
                .split(['/', '\\'])
                .any(|part| part == "." || part == "..")
            || output_type != "output"
        {
            return Err("ComfyUI output reference is invalid.".into());
        }
        let mut url = self.endpoint("/view")?;
        url.query_pairs_mut()
            .append_pair("filename", filename)
            .append_pair("subfolder", subfolder)
            .append_pair("type", output_type);
        let response = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|error| format!("Could not download ComfyUI output: {error}"))?;
        self.read_limited_response(response, 64 * 1024 * 1024).await
    }

    pub(crate) async fn get_system_stats(&self) -> Result<ComfySystemStats, String> {
        let response = self
            .client
            .get(self.system_stats_url.clone())
            .send()
            .await
            .map_err(|error| format!("Could not connect to ComfyUI: {error}"))?;
        let body = self
            .read_limited_response(response, MAX_SYSTEM_STATS_BYTES)
            .await?;

        let payload: SystemStatsPayload = serde_json::from_slice(&body)
            .map_err(|error| format!("ComfyUI returned invalid system stats: {error}"))?;
        Ok(ComfySystemStats {
            comfy_version: payload.system.comfyui_version,
            python_version: payload.system.python_version,
            pytorch_version: payload.system.pytorch_version,
            devices: payload
                .devices
                .into_iter()
                .map(|device| ComfyDevice {
                    name: device.name,
                    device_type: device.device_type,
                    index: device.index,
                    vram_total: device.vram_total,
                    vram_free: device.vram_free,
                })
                .collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::ComfyApiClient;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::{self, Receiver};
    use std::thread;

    fn serve_once(body: &'static str, status: &'static str) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local fixture");
        let port = listener.local_addr().expect("read fixture address").port();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept fixture request");
            let mut request = [0; 1024];
            let _ = stream.read(&mut request).expect("read fixture request");
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nLocation: http://127.0.0.1:9/system_stats\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .expect("write fixture response");
        });
        port
    }

    fn serve_once_capturing_request(
        body: &'static str,
        status: &'static str,
    ) -> (u16, Receiver<Vec<u8>>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local fixture");
        let port = listener.local_addr().expect("read fixture address").port();
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept fixture request");
            let mut request = Vec::new();
            let mut buffer = [0; 2048];
            loop {
                let count = stream.read(&mut buffer).expect("read fixture request");
                request.extend_from_slice(&buffer[..count]);
                let Some(header_end) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n")
                else {
                    continue;
                };
                let headers = String::from_utf8_lossy(&request[..header_end]);
                let content_length = headers
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or_default();
                if request.len() >= header_end + 4 + content_length {
                    break;
                }
            }
            sender.send(request).expect("send captured request");
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .expect("write fixture response");
        });
        (port, receiver)
    }

    #[tokio::test]
    async fn reads_comfy_system_stats_from_a_loopback_server() {
        let port = serve_once(
            r#"{"system":{"comfyui_version":"0.3.26","python_version":"3.12.8","pytorch_version":"2.7.1"},"devices":[{"name":"NVIDIA GeForce RTX 4070 Ti SUPER","type":"cuda","index":0,"vram_total":17171480576,"vram_free":15000000000}]}"#,
            "200 OK",
        );
        let client =
            ComfyApiClient::new("127.0.0.1", port.into()).expect("valid loopback runtime address");
        let stats = client.get_system_stats().await.expect("read system stats");

        assert_eq!(stats.comfy_version.as_deref(), Some("0.3.26"));
        assert_eq!(stats.devices.len(), 1);
        assert_eq!(stats.devices[0].device_type, "cuda");
        assert_eq!(stats.devices[0].vram_total, 17_171_480_576);
        let serialized = serde_json::to_value(stats).expect("serialize native response");
        assert_eq!(serialized["comfyVersion"], "0.3.26");
        assert_eq!(serialized["devices"][0]["type"], "cuda");
        assert_eq!(serialized["devices"][0]["vramTotal"], 17_171_480_576_u64);
    }

    #[tokio::test]
    async fn refuses_to_follow_runtime_redirects() {
        let port = serve_once("{}", "302 Found");
        let client =
            ComfyApiClient::new("127.0.0.1", port.into()).expect("valid loopback runtime address");
        let error = client
            .get_system_stats()
            .await
            .expect_err("redirects are not runtime responses");

        assert!(error.contains("HTTP 302"), "{error}");
    }

    #[tokio::test]
    async fn reads_sampler_and_scheduler_options_from_the_runtime() {
        let port = serve_once(
            r#"{"KSampler":{"input":{"required":{"sampler_name":[["euler","dpmpp_2m"]],"scheduler":[["normal","karras"]]}}}}"#,
            "200 OK",
        );
        let client =
            ComfyApiClient::new("127.0.0.1", port.into()).expect("valid loopback runtime address");
        let (samplers, schedulers) = client
            .get_samplers_and_schedulers()
            .await
            .expect("read sampler options");

        assert_eq!(samplers, ["euler", "dpmpp_2m"]);
        assert_eq!(schedulers, ["normal", "karras"]);
    }

    #[tokio::test]
    async fn lists_checkpoints_from_the_connected_runtime() {
        let port = serve_once(
            r#"["NovaCartoonILV6.safetensors","OtherModel.safetensors"]"#,
            "200 OK",
        );
        let client =
            ComfyApiClient::new("127.0.0.1", port.into()).expect("valid loopback runtime address");

        assert_eq!(
            client.list_checkpoints().await.expect("read checkpoints"),
            ["NovaCartoonILV6.safetensors", "OtherModel.safetensors"]
        );
    }

    #[tokio::test]
    async fn submits_prompt_and_extracts_a_bounded_prompt_id() {
        let port = serve_once(r#"{"prompt_id":"job_123-abc"}"#, "200 OK");
        let client =
            ComfyApiClient::new("127.0.0.1", port.into()).expect("valid loopback runtime address");

        assert_eq!(
            client
                .submit_prompt(
                    &serde_json::json!({"1":{"class_type":"SaveImage"}}),
                    "test-client"
                )
                .await
                .expect("submit prompt"),
            "job_123-abc"
        );
    }

    #[tokio::test]
    async fn requests_latent_previews_when_submitting_a_prompt() {
        let (port, captured_request) =
            serve_once_capturing_request(r#"{"prompt_id":"job_123-abc"}"#, "200 OK");
        let client =
            ComfyApiClient::new("127.0.0.1", port.into()).expect("valid loopback runtime address");
        client
            .submit_prompt(
                &serde_json::json!({"1":{"class_type":"SaveImage"}}),
                "test-client",
            )
            .await
            .expect("submit prompt");

        let request = captured_request.recv().expect("captured prompt request");
        let body_start = request
            .windows(4)
            .position(|bytes| bytes == b"\r\n\r\n")
            .expect("HTTP request headers end");
        let body: serde_json::Value =
            serde_json::from_slice(&request[body_start + 4..]).expect("parse prompt request");

        assert_eq!(body["extra_data"]["preview_method"], "latent2rgb");
    }

    #[tokio::test]
    async fn rejects_invalid_prompt_ids_and_output_traversal() {
        let client =
            ComfyApiClient::new("127.0.0.1", 8188).expect("valid loopback runtime address");

        assert!(client.get_history("../outside").await.is_err());
        assert!(client
            .fetch_output("image.png", "..\\outside", "output")
            .await
            .is_err());
        assert!(client
            .fetch_output("image.png", "C:\\outside", "output")
            .await
            .is_err());
    }

    #[test]
    fn builds_a_loopback_websocket_url_with_a_query_encoded_client_id() {
        let client =
            ComfyApiClient::new("127.0.0.1", 8188).expect("valid loopback runtime address");
        let url = client.websocket_url("client id");

        assert_eq!(url.scheme(), "ws");
        assert_eq!(url.path(), "/ws");
        assert_eq!(
            url.query_pairs()
                .find(|(key, _)| key == "clientId")
                .unwrap()
                .1,
            "client id"
        );
    }

    #[test]
    fn rejects_non_loopback_hosts_and_invalid_ports() {
        for host in ["192.168.1.25", "localhost.example", "0.0.0.0", ""] {
            assert!(
                ComfyApiClient::new(host, 8188).is_err(),
                "unexpectedly accepted host {host:?}"
            );
        }
        assert!(ComfyApiClient::new("::1", 8188).is_ok());
        for port in [0, 80, 65_536] {
            assert!(
                ComfyApiClient::new("127.0.0.1", port).is_err(),
                "unexpectedly accepted port {port}"
            );
        }
    }

    #[tokio::test]
    async fn rejects_runtime_responses_larger_than_one_mibibyte() {
        let body = format!("{{\"padding\":\"{}\"}}", "x".repeat(1024 * 1024));
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind local fixture");
        let port = listener.local_addr().expect("read fixture address").port();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept fixture request");
            let mut request = [0; 1024];
            let _ = stream.read(&mut request).expect("read fixture request");
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .expect("write fixture response");
        });

        let client =
            ComfyApiClient::new("127.0.0.1", port.into()).expect("valid loopback runtime address");
        assert!(
            client.get_system_stats().await.is_err(),
            "oversized runtime response must be rejected"
        );
    }
}
