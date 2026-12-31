use torero::Reply;
use torero::components::{Button, Card, ComponentId, Form, FormField};

use super::language::tr;

pub(super) fn invalid_image() -> &'static str {
    tr(
        "Use a Matador media key or a matador.chat/api/v1/media link.",
        "Usa una chiave media Matador o un link matador.chat/api/v1/media.",
    )
}

pub(super) fn is_none_keyword(value: &str) -> bool {
    value.is_empty()
        || value.eq_ignore_ascii_case("none")
        || value.eq_ignore_ascii_case("nessuno")
        || value.eq_ignore_ascii_case("nessuna")
}

pub(super) fn is_default_keyword(value: &str) -> bool {
    value.eq_ignore_ascii_case("default")
        || value.eq_ignore_ascii_case("predefinito")
        || value.eq_ignore_ascii_case("predefinita")
        || value.eq_ignore_ascii_case("predefinite")
}

pub(super) fn image_form(id: ComponentId, greeting: bool) -> Reply {
    let (title, label) = if greeting {
        (
            tr("Greeting image", "Immagine del saluto"),
            tr(
                "Media link, key, 'default' or 'none'",
                "Link, chiave, 'predefinita' o 'nessuna'",
            ),
        )
    } else {
        (
            tr("Announcement image", "Immagine dell'annuncio"),
            tr("Matador media link or key", "Link o chiave media Matador"),
        )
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

pub(super) fn scene(title: &str, text: &str, picture: Option<&str>) -> Reply {
    let card = Card::new().title(title).text(text);
    private(illustrated(card, picture).expect("validated server picture"))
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

#[cfg(test)]
mod tests {
    use super::{is_default_keyword, is_none_keyword};

    #[test]
    fn none_and_default_keywords_accept_english_and_italian_forms() {
        for value in ["", "none", "NONE", "nessuno", "Nessuna"] {
            assert!(
                is_none_keyword(value),
                "expected none keyword for {value:?}"
            );
        }
        assert!(!is_none_keyword("#8a7cff"));

        for value in [
            "default",
            "DEFAULT",
            "predefinito",
            "Predefinita",
            "predefinite",
        ] {
            assert!(
                is_default_keyword(value),
                "expected default keyword for {value:?}"
            );
        }
        assert!(!is_default_keyword("custom"));
    }
}
