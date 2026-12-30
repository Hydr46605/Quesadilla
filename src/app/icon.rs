use std::sync::Arc;

use torero::ServerCache;
use torero::events::ServerSnapshot;
use torero::ids::ServerId;

// The same names drive media installation and the client's :name: lookup.
macro_rules! pack {
    ($($variant:ident => $name:literal),+ $(,)?) => {
        #[derive(Clone, Copy)]
        pub(crate) enum Icon { $($variant),+ }

        impl Icon {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub fn name(self) -> &'static str {
                match self { $(Self::$variant => $name),+ }
            }

            pub fn png(self) -> &'static [u8] {
                match self {
                    $(Self::$variant => include_bytes!(concat!("../../assets/brand/", $name, ".png"))),+
                }
            }
        }
    }
}

pack! {
    Happy => "q_happy",
    Wink => "q_wink",
    Home => "q_home",
    Check => "q_check",
    Settings => "q_settings",
    Ping => "q_ping",
    Info => "q_info",
    Channel => "q_channel",
    Notice => "q_notice",
    Edit => "q_edit",
    Roles => "q_roles",
    Shield => "q_shield",
    Ticket => "q_ticket",
    Book => "q_book",
    Archive => "q_archive",
}

#[derive(Default)]
pub(crate) struct Icons(Option<Arc<ServerSnapshot>>);

impl Icons {
    pub fn lookup(cache: Option<&ServerCache>, server: Option<&ServerId>) -> Self {
        Self(server.and_then(|id| cache?.server(id)))
    }

    pub fn available(&self, icon: Icon) -> bool {
        self.0
            .as_ref()
            .and_then(|s| s.emoji_names())
            .is_some_and(|names| names.contains(icon.name()))
    }

    pub fn count(&self) -> Option<usize> {
        self.0.as_ref()?.emoji_names()?;
        Some(
            Icon::ALL
                .iter()
                .filter(|&&icon| self.available(icon))
                .count(),
        )
    }

    // Matador only expands emoji in message content, card text and field values.
    pub fn text(&self, icon: Icon, label: &str) -> String {
        if self.available(icon) {
            format!(":{}: {label}", icon.name())
        } else {
            label.to_owned()
        }
    }
}
