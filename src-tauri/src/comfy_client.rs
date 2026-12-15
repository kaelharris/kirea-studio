use reqwest::{redirect::Policy, Client, Url};
use serde::{Deserialize, Serialize};
use std::time::Duration;

const MAX_SYSTEM_STATS_BYTES: usize = 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Clone)]
pub(crate) struct ComfyApiClient {
    client: Client,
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
        let client = Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|error| format!("Could not initialize ComfyUI client: {error}"))?;

        Ok(Self {
            client,
            system_stats_url,
        })
    }

    pub(crate) async fn get_system_stats(&self) -> Result<ComfySystemStats, String> {
        let mut response = self
            .client
            .get(self.system_stats_url.clone())
            .send()
            .await
            .map_err(|error| format!("Could not connect to ComfyUI: {error}"))?;
        if !response.status().is_success() {
            return Err(format!(
                "ComfyUI system stats request failed with HTTP {}.",
                response.status()
            ));
        }
        if response
            .content_length()
            .is_some_and(|length| length > MAX_SYSTEM_STATS_BYTES as u64)
        {
            return Err("ComfyUI system stats response exceeds 1 MiB.".into());
        }

        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| format!("Could not read ComfyUI system stats: {error}"))?
        {
            if body.len().saturating_add(chunk.len()) > MAX_SYSTEM_STATS_BYTES {
                return Err("ComfyUI system stats response exceeds 1 MiB.".into());
            }
            body.extend_from_slice(&chunk);
        }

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
