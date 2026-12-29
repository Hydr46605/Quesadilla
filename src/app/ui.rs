use torero::Reply;
use torero::components::{Button, Card, ComponentId, Form, FormField};

pub(super) const INVALID_IMAGE: &str =
    "Use a Matador media key or a matador.chat/api/v1/media link.";

pub(super) fn image_form(id: ComponentId, greeting: bool) -> Reply {
    let (title, label) = if greeting {
        ("Greeting image", "Media link, key, 'default' or 'none'")
    } else {
        ("Announcement image", "Matador media link or key")
    };
    let field = FormField::new(component("picture"), label, false).expect("static image label");
    Reply::default().with_form(Form::new(id, title, vec![field]).expect("image field"))
}

pub(super) fn private(card: Card) -> Reply {
    Reply::default()
        .private()
        .with_card(card)
        .without_previews()
}

pub(super) fn note(title: &str, text: &str) -> Reply {
    private(Card::new().title(title).text(text))
}

pub(super) fn illustrated(card: Card, picture: Option<&str>) -> torero::Result<Card> {
    match picture {
        Some(key) => card.picture(key),
        None => Ok(card),
    }
}

pub(super) fn button(id: &str, label: &str) -> Button {
    Button::action(component(id), label).expect("nonempty button label")
}

pub(super) fn primary(id: &str, label: &str) -> Button {
    Button::main_action(component(id), label).expect("nonempty button label")
}

pub(super) fn component(id: &str) -> ComponentId {
    ComponentId::parse(id).expect("static action with an optional decimal interaction ID")
}
