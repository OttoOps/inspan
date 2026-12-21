use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::t3::BoxFut;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RunTokens {
    pub input: u64,
    pub output: u64,
}

pub trait TokenSource: Send + Sync {
    fn reports(&self) -> bool;
    fn tokens<'a>(&'a self, thread: &'a str, run: &'a Value) -> BoxFut<'a, Result<Option<RunTokens>>>;
}

/// T3's MCP tools carry no token counts, so this source reports none until they do.
pub struct T3Tokens;

impl TokenSource for T3Tokens {
    fn reports(&self) -> bool {
        false
    }

    fn tokens<'a>(&'a self, _thread: &'a str, _run: &'a Value) -> BoxFut<'a, Result<Option<RunTokens>>> {
        Box::pin(async { Ok(None) })
    }
}
