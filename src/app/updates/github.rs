use std::fmt;
use std::time::Duration;

use serde::Deserialize;
use torero::components::{Button, Card};
use torero::messages::MessagePayload;

use super::Release;

const LIMIT: usize = 1024 * 1024;
const MAX_UPDATE_CARDS: usize = 8;
const FIELD_VALUE_CHARS: usize = 560;
const CARD_VISIBLE_CHARS: usize = 850;
const FOOTER_RESERVE_CHARS: usize = 64;
const CODE_FENCE_CHARS: usize = 8;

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

#[derive(Debug)]
struct Unit {
    heading: String,
    text: String,
}

fn plain_text(text: &str) -> String {
    let mut output = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('[') {
        output.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(close) = after.find("](") else {
            output.push('[');
            rest = after;
            continue;
        };
        let label = &after[..close];
        let tail = &after[close + 2..];
        let Some(end) = tail.find(')') else {
            output.push('[');
            rest = after;
            continue;
        };
        output.push_str(label);
        rest = &tail[end + 1..];
    }
    output.push_str(rest);
    output.replace("**", "").replace("__", "").replace('`', "")
}

fn clean_line(line: &str) -> String {
    plain_text(line)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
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
    let mut code = Vec::<String>::new();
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
            code.push(line.to_owned());
            if in_code {
                current.blocks.push(code.join("\n"));
                code.clear();
            }
            in_code = !in_code;
            continue;
        }
        if in_code {
            code.push(line.to_owned());
            continue;
        }
        if trimmed.is_empty() {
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
    if in_code && !code.is_empty() {
        current.blocks.push(code.join("\n"));
    }
    if !current.blocks.is_empty() {
        sections.push(current);
    }
    sections
}

fn split_block(block: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut remaining = block.trim();
    while remaining.chars().count() > FIELD_VALUE_CHARS {
        let boundary = remaining
            .char_indices()
            .nth(FIELD_VALUE_CHARS)
            .map_or(remaining.len(), |(index, _)| index);
        let split = remaining[..boundary]
            .rfind(char::is_whitespace)
            .filter(|index| *index > 0)
            .unwrap_or(boundary);
        pieces.push(remaining[..split].trim_end().to_owned());
        remaining = remaining[split..].trim_start();
    }
    if !remaining.is_empty() {
        pieces.push(remaining.to_owned());
    }
    pieces
}

fn wrap_block(block: &str, continued_bullet: bool) -> String {
    if block.contains('\n') {
        return block.to_owned();
    }
    let bullet = continued_bullet || block.starts_with("- ") || block.starts_with("* ");
    let continuation = if bullet { "  " } else { "" };
    let mut lines = Vec::new();
    let mut current = if continued_bullet {
        continuation.to_owned()
    } else {
        String::new()
    };
    for word in block.split_whitespace() {
        let addition = word.chars().count() + if current.trim().is_empty() { 0 } else { 1 };
        if !current.trim().is_empty() && current.chars().count() + addition > 72 {
            lines.push(std::mem::take(&mut current));
            current.push_str(continuation);
            current.push_str(word);
        } else {
            if !current.is_empty() && !current.ends_with(char::is_whitespace) {
                current.push(' ');
            }
            current.push_str(word);
        }
    }
    if !current.trim().is_empty() {
        lines.push(current);
    }
    lines.join("\n")
}

fn section_heading(heading: &str, part: usize) -> String {
    let text = if part == 0 {
        heading.to_owned()
    } else {
        format!("{heading} (continued)")
    };
    text.chars().take(96).collect()
}

fn units(sections: Vec<Section>) -> Vec<Unit> {
    let mut units = Vec::new();
    for section in sections {
        let mut part = 0usize;
        let mut current = String::new();
        for block in section.blocks {
            let bullet = block.starts_with("- ") || block.starts_with("* ");
            for (piece_index, piece) in split_block(&block).into_iter().enumerate() {
                let piece = wrap_block(&piece, bullet && piece_index > 0);
                let addition = piece.chars().count() + if current.is_empty() { 0 } else { 2 };
                if !current.is_empty() && current.chars().count() + addition > FIELD_VALUE_CHARS {
                    units.push(Unit {
                        heading: section_heading(&section.heading, part),
                        text: std::mem::take(&mut current),
                    });
                    part += 1;
                }
                if !current.is_empty() {
                    current.push_str("\n\n");
                }
                current.push_str(&piece);
            }
        }
        if !current.is_empty() {
            units.push(Unit {
                heading: section_heading(&section.heading, part),
                text: current,
            });
        }
    }
    units
}

fn pack_units(units: Vec<Unit>, first_frame: usize, next_frame: usize) -> (Vec<Vec<Unit>>, usize) {
    let mut queue = std::collections::VecDeque::from(units);
    let mut cards = Vec::<Vec<Unit>>::new();
    let mut current = Vec::<Unit>::new();
    let mut used = 0usize;
    let mut omitted = 0usize;
    while let Some(unit) = queue.pop_front() {
        if cards.len() == MAX_UPDATE_CARDS {
            omitted += 1 + queue.len();
            break;
        }
        let frame = if cards.is_empty() {
            first_frame
        } else {
            next_frame
        };
        let budget = CARD_VISIBLE_CHARS.saturating_sub(frame);
        let cost = unit.heading.chars().count() + unit.text.chars().count() + CODE_FENCE_CHARS;
        if current.is_empty() || used + cost <= budget {
            used += cost;
            current.push(unit);
            continue;
        }
        cards.push(std::mem::take(&mut current));
        used = 0;
        queue.push_front(unit);
    }
    if !current.is_empty() {
        if cards.len() < MAX_UPDATE_CARDS {
            cards.push(current);
        } else {
            omitted += current.len() + queue.len();
        }
    }
    (cards, omitted)
}

fn code_block(text: &str) -> String {
    if text.contains("```") {
        text.to_owned()
    } else {
        format!("```\n{text}\n```")
    }
}

/// Build one bounded announcement. The first content line is a stable machine
/// marker; the cards carry the human-facing English release notes. Long
/// sections are split at whitespace when possible; oversized parts are
/// counted and the link is the authoritative full text.
pub(crate) fn release_payload(release: &Release) -> torero::Result<MessagePayload> {
    let version = release.tag.trim_start_matches('v');
    let title = format!("Quesadilla {version}");
    let intro = "Stable release notes from the Quesadilla project.";
    let continued_title = format!("{title} — continued");
    let parsed = sections(&release.body);
    let mut units = units(parsed);
    if units.is_empty() {
        units.push(Unit {
            heading: "Highlights".into(),
            text: "Release notes are available on GitHub.".into(),
        });
    }
    let published = if release.published_at.is_empty() {
        0
    } else {
        "Published".chars().count() + 10
    };
    let first_frame =
        title.chars().count() + intro.chars().count() + published + FOOTER_RESERVE_CHARS;
    let next_frame = continued_title.chars().count() + FOOTER_RESERVE_CHARS;
    let (cards, omitted) = pack_units(units, first_frame, next_frame);
    let mut payload = MessagePayload::new(format!("Quesadilla {}", release.tag)).without_previews();
    let card_count = cards.len();
    for (index, fields) in cards.into_iter().enumerate() {
        let mut card = Card::new().color("#8a7cff")?;
        if index == 0 {
            card = card.title(title.clone()).text(intro);
            if !release.published_at.is_empty() {
                card = card.field(
                    "Published",
                    release.published_at.chars().take(10).collect::<String>(),
                );
            }
        } else {
            card = card.title(continued_title.clone());
        }
        for unit in fields {
            card = card.field(unit.heading, code_block(&unit.text));
        }
        if index + 1 == card_count {
            card = if omitted > 0 {
                card.footer("The extract is abbreviated; full notes are on GitHub.")
            } else {
                card.footer("Full notes are available on GitHub.")
            };
        }
        payload = payload.with_card(card);
    }
    let link = Button::link("Full release notes", &release.url)?;
    Ok(payload.with_button(link))
}
