use tokio::time::Instant;
use torero::commands::Command;
use torero::components::{Button, Card, ComponentId};
use torero::interactions::Reply;

pub const NAME: &str = "ping";
pub(super) const REFRESH: &str = "ping-refresh";

pub fn definition() -> Command {
    Command::chat(NAME, "Check bot status and uptime")
}

pub fn response() -> Reply {
    Reply::public_message("Pong.")
}

pub(super) fn status(started: Instant) -> torero::Result<Reply> {
    let seconds = started.elapsed().as_secs();
    let uptime = match seconds {
        0..=59 => format!("{seconds}s"),
        60..=3599 => format!("{}m {}s", seconds / 60, seconds % 60),
        _ => format!("{}h {}m", seconds / 3600, seconds / 60 % 60),
    };
    let card = Card::new()
        .title("Online")
        .text(format!("Running for {uptime}"))
        .color("#69e4b4")?;
    Ok(response()
        .with_card(card)
        .with_button(Button::action(ComponentId::parse(REFRESH)?, "Refresh")?))
}
