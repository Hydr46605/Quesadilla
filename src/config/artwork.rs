use std::fs::{self, File};
use std::io::{ErrorKind, Read, Write};
use std::path::Path;

use torero::Client;
use torero::profile::MAX_IMAGE_BYTES;

use super::{HELP_PICTURE, PING_PICTURE, server};
use crate::error::{QuesadillaError::Artwork, Result};

const DIRECTORY: &str = ".quesadilla-art";
const ICON_STRIP: &str = "MATADOR_ICONS_PICTURE_V3";
const ARTWORK: [(&str, &[u8]); 23] = [
    (HELP_PICTURE, include_bytes!("../../assets/brand/help.gif")),
    (PING_PICTURE, include_bytes!("../../assets/brand/ping.gif")),
    (
        server::WELCOME,
        include_bytes!("../../assets/brand/welcome.gif"),
    ),
    (
        server::GOODBYE,
        include_bytes!("../../assets/brand/goodbye.gif"),
    ),
    (ICON_STRIP, include_bytes!("../../assets/brand/icons.png")),
    (
        server::SETUP,
        include_bytes!("../../assets/brand/setup.gif"),
    ),
    (server::TEA, include_bytes!("../../assets/brand/tea.gif")),
    (server::HOME, include_bytes!("../../assets/brand/home.gif")),
    (
        server::CHANNEL,
        include_bytes!("../../assets/brand/channel.gif"),
    ),
    (
        server::SETTINGS,
        include_bytes!("../../assets/brand/settings.gif"),
    ),
    (
        server::TOOLS,
        include_bytes!("../../assets/brand/tools.gif"),
    ),
    (
        server::TICKET,
        include_bytes!("../../assets/brand/ticket.gif"),
    ),
    (
        server::ROLES,
        include_bytes!("../../assets/brand/roles.gif"),
    ),
    (
        server::MODERATION,
        include_bytes!("../../assets/brand/moderation.gif"),
    ),
    (server::FAQ, include_bytes!("../../assets/brand/faq.gif")),
    (
        server::ARRIVAL,
        include_bytes!("../../assets/brand/arrival.gif"),
    ),
    (
        server::GUARD,
        include_bytes!("../../assets/brand/guard.gif"),
    ),
    (
        server::BACKUP,
        include_bytes!("../../assets/brand/backup.gif"),
    ),
    (
        server::VERIFIED,
        include_bytes!("../../assets/brand/verified.gif"),
    ),
    (
        server::TICKET_OPEN,
        include_bytes!("../../assets/brand/ticket-open.gif"),
    ),
    (
        server::TICKET_DESK,
        include_bytes!("../../assets/brand/ticket-desk.gif"),
    ),
    (
        server::TICKET_CLOSED,
        include_bytes!("../../assets/brand/ticket-closed.gif"),
    ),
    (
        server::TICKET_ARCHIVE,
        include_bytes!("../../assets/brand/ticket-archive.gif"),
    ),
];

pub(crate) fn media_key(value: &str) -> Option<String> {
    let raw = value.trim();
    let path = raw
        .strip_prefix("https://matador.chat/api/v1/media/")
        .or_else(|| raw.strip_prefix("matador.chat/api/v1/media/"))
        .or_else(|| raw.strip_prefix("/api/v1/media/"));
    let Some(path) = path else {
        return server::picture("picture", Some(raw)).ok()?;
    };
    // Matador's download path omits the prefix on uploaded media names.
    let path = path
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .trim_matches('/');
    let path = path
        .rsplit_once('.')
        .and_then(|(stem, extension)| {
            matches!(extension, "gif" | "png" | "jpg" | "jpeg" | "webp").then_some(stem)
        })
        .unwrap_or(path);
    let name = server::picture("picture", Some(path)).ok()??;
    if name.starts_with("u-") {
        return Some(name);
    }
    server::picture("picture", Some(&format!("u-{name}"))).ok()?
}

pub(super) fn installed(name: &str) -> Result<Option<String>> {
    let name = if name == server::ICONS {
        ICON_STRIP
    } else {
        name
    };
    let mut key = String::new();
    match File::open(Path::new(DIRECTORY).join(name)) {
        Ok(file) => file
            .take(257)
            .read_to_string(&mut key)
            .map_err(|_| Artwork)?,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Artwork),
    };
    server::picture("installed picture", Some(&key))
}

async fn upload(client: &Client, bytes: Vec<u8>) -> Result<String> {
    let receipt = client.upload_avatar(bytes).await?;
    server::picture("media receipt", Some(receipt.as_str()))?.ok_or(Artwork)
}

pub async fn install(client: &Client) -> Result<()> {
    fs::create_dir_all(DIRECTORY).map_err(|_| Artwork)?;
    for (name, bytes) in ARTWORK {
        if installed(name)?.is_some() {
            println!("{name}: already installed");
            continue;
        }
        let key = upload(client, bytes.to_vec()).await?;
        let mut file = File::create_new(Path::new(DIRECTORY).join(name)).map_err(|_| Artwork)?;
        file.write_all(key.as_bytes()).map_err(|_| Artwork)?;
        println!("{name}: installed");
    }
    Ok(())
}

pub async fn upload_file(client: &Client, path: &Path) -> Result<String> {
    let file = File::open(path).map_err(|_| Artwork)?;
    if !file.metadata().map_err(|_| Artwork)?.is_file() {
        return Err(Artwork);
    }
    let mut image = Vec::new();
    file.take(MAX_IMAGE_BYTES as u64 + 1)
        .read_to_end(&mut image)
        .map_err(|_| Artwork)?;
    if image.len() > MAX_IMAGE_BYTES {
        return Err(Artwork);
    }
    upload(client, image).await
}

#[cfg(test)]
mod tests {
    use super::media_key;

    #[test]
    fn media_keys_accept_uploaded_names_and_matador_download_links() {
        assert_eq!(media_key("u-image"), Some("u-image".into()));
        assert_eq!(
            media_key("https://matador.chat/api/v1/media/image"),
            Some("u-image".into())
        );
        assert_eq!(
            media_key("https://matador.chat/api/v1/media/u-image"),
            Some("u-image".into())
        );
        assert_eq!(
            media_key("matador.chat/api/v1/media/image.gif?download=1"),
            Some("u-image".into())
        );
        assert_eq!(
            media_key("/api/v1/media/image.png#preview"),
            Some("u-image".into())
        );
    }

    #[test]
    fn media_keys_reject_paths_queries_and_other_urls() {
        assert_eq!(media_key("https://example.com/image.gif"), None);
        assert_eq!(media_key("https://matador.chat/api/v1/media/a/b"), None);
        assert_eq!(media_key("image?download=1"), None);
        assert_eq!(media_key(""), None);
    }
}
