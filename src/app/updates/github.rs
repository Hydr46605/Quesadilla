use std::fmt;
use std::time::Duration;

use serde::Deserialize;
use torero::components::{Button, Card};
use torero::messages::MessagePayload;

use super::Release;

const LIMIT: usize = 1024 * 1024;
const MAX_SECTIONS: usize = 6;
const MAX_SECTION_CHARS: usize = 1100;
const MAX_TOTAL_CHARS: usize = 4200;

#[derive(Clone)]
pub(super) struct GitHub {
    endpoint: String,
    http: reqwest::Client,
}

pub(super) enum Download {
    Unmodified,
    Fresh {
        etag: Option<String>,
        payload: String,
    },
    Unavailable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CatalogError {
    InvalidJson,
    NoStableReleases,
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson => f.write_str("invalid GitHub release catalog"),
            Self::NoStableReleases => f.write_str("no stable Quesadilla 2.x releases"),
        }
    }
}

impl std::error::Error for CatalogError {}

impl GitHub {
    pub(super) fn production() -> Self {
        Self::new(super::GITHUB_RELEASES)
    }

    pub(super) fn new(endpoint: impl Into<String>) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(concat!("Quesadilla/", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(5))
            .build()
            .expect("static GitHub client settings");
        Self {
            endpoint: endpoint.into(),
            http,
        }
    }

    /// Download at most one bounded response. Redirects are never followed:
    /// the production endpoint is fixed and a redirect is evidence, not a
    /// location to trust with a release catalog.
    pub(super) async fn download(&self, etag: Option<&str>) -> Download {
        let mut request = self
            .http
            .get(&self.endpoint)
            .header("accept", "application/vnd.github+json");
        if let Some(etag) = etag {
            request = request.header("if-none-match", etag);
        }
        let mut response = match request.send().await {
            Ok(response) => response,
            Err(_) => return Download::Unavailable,
        };
        if response.status() == reqwest::StatusCode::NOT_MODIFIED {
            return Download::Unmodified;
        }
        if response.status() != reqwest::StatusCode::OK
            || response
                .content_length()
                .is_some_and(|size| size > LIMIT as u64)
        {
            return Download::Unavailable;
        }
        let etag = response
            .headers()
            .get("etag")
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let mut bytes = Vec::new();
        loop {
            let chunk = match response.chunk().await {
                Ok(Some(chunk)) => chunk,
                Ok(None) => break,
                Err(_) => return Download::Unavailable,
            };
            if chunk.len() > LIMIT.saturating_sub(bytes.len()) {
                return Download::Unavailable;
            }
            bytes.extend_from_slice(&chunk);
        }
        let Ok(payload) = String::from_utf8(bytes) else {
            return Download::Unavailable;
        };
        if parse_catalog(&payload).is_err() {
            return Download::Unavailable;
        }
        Download::Fresh { etag, payload }
    }
}

#[derive(Deserialize)]
struct WireRelease {
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    html_url: String,
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

fn version(tag: &str) -> Option<(u64, u64, u64)> {
    let rest = tag.strip_prefix('v')?;
    let mut parts = rest.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub(crate) fn parse_catalog(payload: &str) -> Result<Vec<Release>, CatalogError> {
    let wire: Vec<WireRelease> =
        serde_json::from_str(payload).map_err(|_| CatalogError::InvalidJson)?;
    let mut releases = wire
        .into_iter()
        .filter(|release| !release.draft && !release.prerelease)
        .filter_map(|release| {
            let version = version(&release.tag_name)?;
            if version.0 != 2
                || release.html_url.trim().is_empty()
                || !release
                    .html_url
                    .starts_with("https://github.com/Hydr46605/Quesadilla/releases/")
                || release.html_url.chars().any(char::is_control)
            {
                return None;
            }
            Some((
                version,
                Release {
                    tag: release.tag_name,
                    name: release.name.unwrap_or_default(),
                    body: release.body.unwrap_or_default(),
                    url: release.html_url,
                    published_at: release.published_at.unwrap_or_default(),
                },
            ))
        })
        .collect::<Vec<_>>();
    releases.sort_by_key(|(version, _)| *version);
    releases.dedup_by_key(|(_, release)| release.tag.clone());
    if releases.is_empty() {
        return Err(CatalogError::NoStableReleases);
    }
    Ok(releases.into_iter().map(|(_, release)| release).collect())
}

/// Extract the exact first-line marker emitted by `release_payload`. The
/// caller must additionally require bot authorship before trusting it.
pub(crate) fn marker_tag(content: &str) -> Option<String> {
    let line = content.lines().next()?.trim();
    let rest = line.strip_prefix("Quesadilla v")?;
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(rest.len());
    let candidate = &rest[..end];
    let valid_tail =
        end == rest.len() || rest[end..].starts_with(' ') || rest[end..].starts_with('—');
    if !valid_tail {
        return None;
    }
    let (major, _, _) = version(&format!("v{candidate}"))?;
    (major == 2).then(|| format!("v{candidate}"))
}

#[derive(Debug)]
struct Section {
    heading: String,
    blocks: Vec<String>,
}

fn clean_line(line: &str) -> String {
    line.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Parse the release Markdown into sections and logical bullets. Continuation
/// lines produced by changelog wrapping are joined before layout, so a long
/// bullet is never interpreted as several independent facts.
fn sections(body: &str) -> Vec<Section> {
    let mut sections = Vec::<Section>::new();
    let mut current = Section {
        heading: "Highlights".into(),
        blocks: Vec::new(),
    };
    let mut paragraph = Vec::<String>::new();
    let mut in_code = false;

    fn flush_paragraph(paragraph: &mut Vec<String>, current: &mut Section) {
        if !paragraph.is_empty() {
            let text = clean_line(&paragraph.join(" "));
            if !text.is_empty() {
                current.blocks.push(text);
            }
            paragraph.clear();
        }
    }

    for raw in body.replace("\r\n", "\n").lines() {
        let line = raw.trim_end();
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            flush_paragraph(&mut paragraph, &mut current);
            in_code = !in_code;
            continue;
        }
        if in_code || trimmed.is_empty() {
            flush_paragraph(&mut paragraph, &mut current);
            continue;
        }
        if let Some(heading) = trimmed
            .strip_prefix("### ")
            .or_else(|| trimmed.strip_prefix("## "))
        {
            flush_paragraph(&mut paragraph, &mut current);
            if !current.blocks.is_empty() {
                sections.push(current);
            }
            current = Section {
                heading: clean_line(heading.trim_matches('#').trim()),
                blocks: Vec::new(),
            };
            continue;
        }
        if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
            flush_paragraph(&mut paragraph, &mut current);
            current.blocks.push(clean_line(trimmed));
            continue;
        }
        if let Some(last) = current.blocks.last_mut()
            && paragraph.is_empty()
            && (line.starts_with(' ') || line.starts_with('\t'))
        {
            let continuation = clean_line(trimmed);
            if !continuation.is_empty() {
                last.push(' ');
                last.push_str(&continuation);
            }
            continue;
        }
        paragraph.push(trimmed.to_owned());
    }
    flush_paragraph(&mut paragraph, &mut current);
    if !current.blocks.is_empty() {
        sections.push(current);
    }
    sections
}

fn fit_section(blocks: &[String], remaining: usize) -> (String, usize) {
    let mut used = 0usize;
    let mut accepted = Vec::new();
    let mut omitted = 0usize;
    for (index, block) in blocks.iter().enumerate() {
        let cost = block.chars().count() + if accepted.is_empty() { 0 } else { 2 };
        let limit = remaining.saturating_sub(used).min(MAX_SECTION_CHARS);
        if cost <= limit {
            accepted.push(block.clone());
            used += cost;
        } else {
            omitted += blocks.len() - index;
            break;
        }
    }
    if omitted > 0 {
        accepted.push(format!(
            "+{omitted} more item(s) in the full release notes."
        ));
    }
    (accepted.join("\n\n"), omitted)
}

/// Build one bounded announcement. The first content line is a stable machine
/// marker; the card carries the human-facing English release notes. Long
/// sections are never cut inside a bullet: omitted complete bullets are counted
/// and the link is the authoritative full text.
pub(crate) fn release_payload(release: &Release) -> torero::Result<MessagePayload> {
    let version = release.tag.trim_start_matches('v');
    let title = format!("Quesadilla {version}");
    let mut card = Card::new()
        .title(title)
        .text("Stable release notes from the Quesadilla project.")
        .color("#8a7cff")?;
    if !release.published_at.is_empty() {
        card = card.field(
            "Published",
            release.published_at.chars().take(10).collect::<String>(),
        );
    }

    let parsed = sections(&release.body);
    let section_count = parsed.len();
    let mut total = 0usize;
    let mut hidden_sections = 0usize;
    for section in parsed.into_iter().take(MAX_SECTIONS) {
        let remaining = MAX_TOTAL_CHARS.saturating_sub(total);
        let (text, _) = fit_section(&section.blocks, remaining);
        if text.trim().is_empty() {
            hidden_sections += 1;
            continue;
        }
        total += text.chars().count();
        card = card.field(section.heading.chars().take(96).collect::<String>(), text);
    }
    hidden_sections += section_count.saturating_sub(MAX_SECTIONS);
    if hidden_sections > 0 {
        card = card.footer(format!(
            "{hidden_sections} additional section(s) are in the full GitHub release notes."
        ));
    } else {
        card = card.footer("Full notes are available on GitHub.");
    }
    let link = Button::link("Full release notes", &release.url)?;
    Ok(MessagePayload::new(format!("Quesadilla {}", release.tag))
        .without_previews()
        .with_card(card)
        .with_button(link))
}
