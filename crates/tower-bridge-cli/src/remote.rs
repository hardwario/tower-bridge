//! The running desktop app or `tower-bridge-cli run`, reached through its
//! local API server: it holds the bridge, so commands go to it.

use anyhow::Result;
use tower_bridge_service::lock::Holder;
use tower_bridge_service::remote::{Client, RemoteError};
use tower_bridge_service::settings::Settings;

use crate::exit;

pub struct Remote {
    client: Client,
    /// The shared settings, for display preferences.
    pub settings_file: std::path::PathBuf,
    /// Who runs, for messages.
    pub holder: Holder,
}

impl Remote {
    pub fn new(
        port: u16,
        settings: &Settings,
        holder: Holder,
        settings_file: std::path::PathBuf,
    ) -> Self {
        Self {
            client: Client::new(
                format!("127.0.0.1:{port}"),
                settings.api.token.clone(),
                None,
            ),
            settings_file,
            holder,
        }
    }

    /// Where it is reached, for messages.
    pub fn url(&self) -> String {
        format!("http://{}", self.client.address())
    }

    /// Ask it through `f`, with the CLI's messages and exit codes.
    pub fn run<T>(&self, f: impl FnOnce(&Client) -> Result<T, RemoteError>) -> Result<T> {
        f(&self.client).map_err(|e| match e {
            RemoteError::Io(e) => crate::failure(
                exit::BUSY,
                format!(
                    "{} holds the bridge, but its API server at {} does not answer: {e}",
                    self.holder,
                    self.url()
                ),
                Some("check the API server in its settings (enabled, port), or stop it"),
            ),
            RemoteError::Status {
                status: 401,
                message,
                ..
            } => crate::failure(
                exit::ERROR,
                format!("{} refused the access token: {message}", self.holder),
                Some(
                    "the token in settings.json no longer matches (restart it), or another program answers on this port (give one of them another api.port)",
                ),
            ),
            RemoteError::Status { status: 403, .. } => crate::failure(
                exit::ERROR,
                format!("{} does not allow changes over its API", self.holder),
                Some(
                    "turn on Allow changes (in the app: Settings, API & MCP), or `config set api.allow_control true` while it is stopped",
                ),
            ),
            RemoteError::Status {
                status: 404,
                code,
                message,
            } if code.starts_with("no_") || code == "not_found" => {
                crate::failure(exit::NOT_FOUND, message, None)
            }
            RemoteError::Status {
                status, message, ..
            } => anyhow::anyhow!("{} answered {status}: {message}", self.holder),
            RemoteError::Invalid(e) => {
                anyhow::anyhow!("cannot read the answer of {}: {e}", self.holder)
            }
            RemoteError::OldDashboardLink(_) => crate::failure(
                exit::ERROR,
                e.to_string(),
                Some("or leave out --metrics and --no-token"),
            ),
            RemoteError::Certificate(_) | RemoteError::NotTls(_) => anyhow::anyhow!(e),
        })
    }
}
