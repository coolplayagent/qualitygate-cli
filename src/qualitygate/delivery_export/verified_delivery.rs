//! Bind passing full checks to an artifact made from exactly the checked bytes.
use super::delivery_contracts::ExportReport;
use crate::application::CheckOptions;
use anyhow::{Result, ensure};
use std::path::PathBuf;

pub async fn check(
    options: CheckOptions,
    expected_base: Option<&str>,
    destination: PathBuf,
) -> Result<ExportReport> {
    check_with_expected_content(options, expected_base, None, destination).await
}

/// Verify a selected candidate before running producers or writing a package.
pub async fn check_with_expected_content(
    options: CheckOptions,
    expected_base: Option<&str>,
    expected_content_digest: Option<&str>,
    destination: PathBuf,
) -> Result<ExportReport> {
    ensure!(
        options.profile == "full"
            && options.snapshot_options.scope == crate::domain::check_scope::CheckScope::Delivery
            && options.snapshot_options.path_filter.is_none()
            && !matches!(options.selection, crate::snapshot::Selection::Path { .. }),
        "Delivery export requires a full unfiltered check"
    );
    let (crate::application::PersistedCheck { report, .. }, snapshot) =
        crate::application::check_and_snapshot(options, expected_base, expected_content_digest)
            .await?;
    let delivery = if report.delivery_eligibility().eligible {
        Some(
            tokio::task::spawn_blocking(move || {
                crate::snapshot::delivery::export(&snapshot, &destination)
            })
            .await??,
        )
    } else {
        None
    };
    Ok(ExportReport {
        schema_version: 1,
        kind: "delivery_check".into(),
        report,
        delivery,
    })
}
