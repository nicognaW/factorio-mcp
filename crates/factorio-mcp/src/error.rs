use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("RCON error: {0}")]
    Rcon(String),

    #[error("RCON authentication failed: {0}")]
    RconAuth(String),

    #[error("Factorio Lua error: {0}")]
    Factorio(String),

    #[error("Blueprint error: {0}")]
    Blueprint(String),

    #[error("Library error: {0}")]
    Library(String),

    #[error("Config error: {0}")]
    Config(String),

    #[error("Tool error: {0}")]
    Tool(String),

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, Error>;
