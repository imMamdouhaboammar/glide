//! Privacy guards: target-app scoping, excluded bundle IDs, and secret redaction.

use crate::ax::WindowInfo;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InputMode {
    DryRun,
    Background,
    Drive,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PrivacyPolicy {
    pub target_app: Option<String>,
    pub exclude_bundle_ids: Vec<String>,
    pub redact_secrets: bool,
}

impl PrivacyPolicy {
    /// Returns true if the given app/bundle is permitted to be observed.
    pub fn allows_app(&self, bundle_or_name: &str) -> bool {
        let low = bundle_or_name.to_ascii_lowercase();
        if self
            .exclude_bundle_ids
            .iter()
            .any(|ex| ex.eq_ignore_ascii_case(&low))
        {
            return false;
        }
        if let Some(target) = &self.target_app {
            return target.eq_ignore_ascii_case(&low);
        }
        true
    }

    /// Filters a window list down to permitted windows under this policy.
    pub fn filter_windows<'a>(&self, windows: &'a [WindowInfo]) -> Vec<&'a WindowInfo> {
        windows
            .iter()
            .filter(|w| self.allows_app(&w.owner_name))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_target_and_exclude_lists() {
        let policy = PrivacyPolicy {
            target_app: Some("Notes".into()),
            exclude_bundle_ids: vec!["com.1password.1password".into()],
            redact_secrets: true,
        };
        assert!(policy.allows_app("Notes"));
        assert!(!policy.allows_app("Safari"));
        assert!(!policy.allows_app("com.1password.1password"));
    }
}
