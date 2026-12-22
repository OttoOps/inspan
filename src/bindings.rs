use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ts_rs::{Config, ExportError, TS};

use crate::auto_update::AutoUpdate;
use crate::auto_update::offer::AutoUpdateOffer;
use crate::board::{BoardState, ModelSettingBody};
use crate::board_layouts::{BoardLayouts, BucketBody, LayoutDeleted, LayoutSaved, PresetBody};
use crate::board_overrides::{
    LaunchOverrides, ProjectModelBody, ProjectModelClearBody, RepoModelBody, RepoModelClearBody,
};
use crate::board_theme_sessions::{ThemeSession, ThemeSessionDeleted, ThemeTurnBody};
use crate::board_themes::{
    BoardThemes, ThemeDeleted, ThemeDescribeBody, ThemePickBody, ThemePicked, ThemeRefused, ThemeSaved, ThemeStale,
};
use crate::board_update::{UpdateRefused, UpdateStarted};
use crate::contexts::{ContextBody, ContextDeleted, ContextList, ContextSaved};
use crate::flow::FlowView;
use crate::flow_bulk::{BulkFlowArgs, BulkFlowResponse};
use crate::flow_run::Preview;
use crate::routing::UsageStats;
use crate::settings::{Saved, SettingsBody, SettingsView};
use crate::theme::openvsx::{OpenVsxInstall, OpenVsxInstallBody, OpenVsxSearch};
use crate::typesafe_key::{TypesafeKeyBody, TypesafeKeyStatus, TypesafeKeyTest};
use crate::unridden::{UnriddenCancelBody, UnriddenInstallBody, UnriddenModelBody, UnriddenStatus};
use crate::unridden_run::{UnriddenTest, UnriddenWorker};
use crate::web::VoiceStatus;

const WRITE: &str = "INSPAN_WRITE_BINDINGS";

fn generated() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("web/src/api/generated")
}

fn export(dir: &Path) -> Result<(), ExportError> {
    let cfg = Config::new().with_out_dir(dir).with_large_int("number");
    BoardState::export_all(&cfg)?;
    FlowView::export_all(&cfg)?;
    Preview::export_all(&cfg)?;
    BulkFlowArgs::export_all(&cfg)?;
    BulkFlowResponse::export_all(&cfg)?;
    UsageStats::export_all(&cfg)?;
    SettingsView::export_all(&cfg)?;
    SettingsBody::export_all(&cfg)?;
    Saved::export_all(&cfg)?;
    ContextList::export_all(&cfg)?;
    ContextSaved::export_all(&cfg)?;
    ContextDeleted::export_all(&cfg)?;
    ContextBody::export_all(&cfg)?;
    VoiceStatus::export_all(&cfg)?;
    BoardLayouts::export_all(&cfg)?;
    LayoutSaved::export_all(&cfg)?;
    LayoutDeleted::export_all(&cfg)?;
    PresetBody::export_all(&cfg)?;
    BucketBody::export_all(&cfg)?;
    BoardThemes::export_all(&cfg)?;
    ThemeSaved::export_all(&cfg)?;
    ThemeDeleted::export_all(&cfg)?;
    ThemePicked::export_all(&cfg)?;
    ThemeRefused::export_all(&cfg)?;
    ThemeStale::export_all(&cfg)?;
    ThemePickBody::export_all(&cfg)?;
    ThemeDescribeBody::export_all(&cfg)?;
    ThemeSession::export_all(&cfg)?;
    ThemeTurnBody::export_all(&cfg)?;
    ThemeSessionDeleted::export_all(&cfg)?;
    OpenVsxSearch::export_all(&cfg)?;
    OpenVsxInstall::export_all(&cfg)?;
    OpenVsxInstallBody::export_all(&cfg)?;
    AutoUpdate::export_all(&cfg)?;
    AutoUpdateOffer::export_all(&cfg)?;
    UpdateStarted::export_all(&cfg)?;
    UpdateRefused::export_all(&cfg)?;
    TypesafeKeyStatus::export_all(&cfg)?;
    TypesafeKeyBody::export_all(&cfg)?;
    TypesafeKeyTest::export_all(&cfg)?;
    crate::components::Components::export_all(&cfg)?;
    crate::components::drawbar::DrawbarReview::export_all(&cfg)?;
    UnriddenStatus::export_all(&cfg)?;
    UnriddenWorker::export_all(&cfg)?;
    UnriddenTest::export_all(&cfg)?;
    UnriddenModelBody::export_all(&cfg)?;
    UnriddenInstallBody::export_all(&cfg)?;
    UnriddenCancelBody::export_all(&cfg)?;
    LaunchOverrides::export_all(&cfg)?;
    RepoModelBody::<ModelSettingBody>::export_all(&cfg)?;
    RepoModelClearBody::export_all(&cfg)?;
    ProjectModelBody::<ModelSettingBody>::export_all(&cfg)?;
    ProjectModelClearBody::export_all(&cfg)?;
    Ok(())
}

fn files(dir: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else { return out };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            for (rel, text) in files(&path) {
                out.insert(format!("{}/{rel}", entry.file_name().to_string_lossy()), text);
            }
        } else {
            out.insert(entry.file_name().to_string_lossy().into_owned(), std::fs::read_to_string(&path).unwrap());
        }
    }
    out
}

#[test]
fn committed_bindings_match_the_rust_types() {
    if std::env::var_os(WRITE).is_some() {
        let _ = std::fs::remove_dir_all(generated());
        export(&generated()).unwrap();
        return;
    }
    let fresh = tempfile::tempdir().unwrap();
    export(fresh.path()).unwrap();
    let want = files(fresh.path());
    let have = files(&generated());
    let drifted: Vec<&String> = want
        .keys()
        .chain(have.keys())
        .filter(|name| want.get(*name) != have.get(*name))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    assert!(
        drifted.is_empty(),
        "web/src/api/generated/ is out of date for {drifted:?}; regenerate it with `{WRITE}=1 cargo test --lib bindings`"
    );
}
