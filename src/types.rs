use serde::{Deserialize, Serialize};
use serde_json::Value;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub struct Error {
    pub status: u16,
    pub message: String,
    pub upstream: Option<u16>,
    pub uncertain: bool,
}
impl Error {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
            upstream: None,
            uncertain: false,
        }
    }
    pub fn reject(message: impl Into<String>) -> Self {
        Self::new(409, message)
    }
    pub fn http(status: u16) -> Self {
        Self {
            upstream: Some(status),
            ..Self::new(502, format!("商城或客户端返回 HTTP {status}。"))
        }
    }
}
pub fn rows(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}
pub fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}
pub fn be(value: &Value) -> bool {
    matches!(value.as_str(), Some("IP" | "BE" | "lol_blue_essence"))
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub key: String,
    pub item_id: u64,
    pub inventory_type: String,
    pub sub_inventory_type: String,
    pub name: String,
    pub champion: String,
    pub skin: String,
    pub colors: Vec<String>,
    pub image: String,
    #[serde(skip)]
    pub asset: String,
    pub price: u64,
    pub currency: String,
    pub owned: bool,
    pub needs_skin: bool,
    pub pending: bool,
}
impl Item {
    pub fn matches(&self, key: &Value) -> bool {
        key["itemId"].as_u64() == Some(self.item_id)
            && key["inventoryType"].as_str() == Some(&self.inventory_type)
    }
}
#[derive(Deserialize)]
pub struct Order {
    pub account: String,
    pub key: String,
    pub price: u64,
}
