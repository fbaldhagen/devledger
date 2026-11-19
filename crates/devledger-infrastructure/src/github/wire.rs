//! Shapes of GitHub's JSON responses (private to the adapter).

use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub(super) struct DeviceCodeBody {
    pub device_code: Option<String>,
    pub user_code: Option<String>,
    pub verification_uri: Option<String>,
    pub expires_in: Option<u64>,
    pub interval: Option<u64>,
    pub error: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(super) struct TokenBody {
    pub access_token: Option<String>,
    pub error: Option<String>,
    pub interval: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub(super) struct UserBody {
    pub login: String,
    pub id: u64,
}
