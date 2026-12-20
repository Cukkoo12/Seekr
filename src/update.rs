//! Update notice: asks GitHub which release is the latest (one small HTTPS request, no personal data).

use crate::embed::BoxError;
use std::time::Duration;

const LATEST_URL: &str = "https://api.github.com/repos/Cukkoo12/seekr/releases/latest";

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    pub version: String,
    pub url: String,
}

/// Parse GitHub's "latest release" JSON.
pub fn parse_release(json: &str) -> Option<Release> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let tag = v["tag_name"].as_str()?;
    Some(Release { version: tag.trim_start_matches('v').to_string(), url: v["html_url"].as_str()?.to_string() })
}

/// True if `latest` is a higher dotted version than `current` ("0.10.0" > "0.9.2").
pub fn is_newer(latest: &str, current: &str) -> bool {
    let parts = |s: &str| -> Vec<u64> { s.split('.').map(|p| p.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0)).collect() };
    let (a, b) = (parts(latest), parts(current));
    (0..a.len().max(b.len())).map(|i| (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0))).find(|(x, y)| x != y).is_some_and(|(x, y)| x > y)
}

/// The latest release if it is newer than this build.
pub fn check() -> Result<Option<Release>, BoxError> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build())
        .timeout_global(Some(Duration::from_secs(15)))
        .user_agent(format!("Seekr/{}", crate::VERSION))
        .build()
        .into();
    let body = agent.get(LATEST_URL).header("Accept", "application/vnd.github+json").call()?.into_body().read_to_string()?;
    let release = parse_release(&body).ok_or("unexpected answer from GitHub")?;
    Ok(is_newer(&release.version, crate::VERSION).then_some(release))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically() {
        assert!(is_newer("0.5.0", "0.4.0"));
        assert!(is_newer("0.10.0", "0.9.2"));
        assert!(is_newer("1.0", "0.9.9"));
        assert!(!is_newer("0.4.0", "0.4.0"));
        assert!(!is_newer("0.3.9", "0.4.0"));
    }

    #[test]
    fn github_json_is_parsed() {
        let r = parse_release(r#"{"tag_name":"v0.5.0","html_url":"https://github.com/Cukkoo12/seekr/releases/tag/v0.5.0","name":"x"}"#).unwrap();
        assert_eq!(r, Release { version: "0.5.0".into(), url: "https://github.com/Cukkoo12/seekr/releases/tag/v0.5.0".into() });
        assert!(parse_release("{}").is_none());
    }
}
