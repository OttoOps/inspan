#[path = "../common/mod.rs"]
mod common;
#[path = "../support/http_server.rs"]
mod http_server;

mod board;
mod board_api;
mod board_layouts;
mod board_themes;
mod cli;
mod config_edit;
#[cfg(unix)]
mod config_paths;
mod config_reload;
mod detached;
mod flow;
mod flow_bulk;
mod flow_chaos;
#[cfg(unix)]
mod github_app;
mod gitlab;
mod gitlab_merge;
mod gitlab_pr;
mod harness;
mod issues;
mod launch_request;
mod lifecycle;
mod limit_watcher;
mod live_github;
mod live_gitlab;
mod loose_cards;
mod loose_prs;
mod mcp_http;
mod memory;
mod merge;
mod merge_answer;
#[cfg(not(windows))]
mod migrate;
mod peer;
mod pending;
mod pools;
mod pr_chaos;
mod pr_events;
mod reconcile;
mod relay;
mod reviewer_chain;
#[cfg(unix)]
mod reviewer_credentials;
mod reviewer_git_bash;
mod routing;
mod sandbox;
mod settings;
mod setup;
mod setup_steps;
mod skills_install;
mod slots;
mod standalone_prs;
mod t3_http;
mod trackers;
mod types;
mod update;
mod upstream_catalog;
mod upstream_client;
mod upstream_e2e;
mod upstream_manager;
mod voice;
mod web_app;
mod wf;
mod workflow_paths;
