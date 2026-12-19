use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveStatus {
    pub status: &'static str,
    pub service: &'static str,
}

impl LiveStatus {
    pub fn ok() -> Self {
        Self {
            status: "live",
            service: "fio",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadyStatus {
    pub status: &'static str,
    pub database: &'static str,
}

impl ReadyStatus {
    pub fn ready() -> Self {
        Self {
            status: "ready",
            database: "up",
        }
    }

    pub fn unavailable() -> Self {
        Self {
            status: "unavailable",
            database: "down",
        }
    }
}
