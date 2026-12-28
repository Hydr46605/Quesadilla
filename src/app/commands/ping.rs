use torero::commands::Command;
use torero::interactions::Reply;

pub const NAME: &str = "ping";

pub fn definition() -> Command {
    Command::chat(NAME, "Check whether Quesadilla is answering")
}

pub fn response() -> Reply {
    Reply::public_message("Pong.")
}
