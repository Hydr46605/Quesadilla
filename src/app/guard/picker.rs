use torero::components::{Menu, MenuChoice};

use super::*;

pub(super) fn channels(server: &ServerSnapshot) -> Vec<(MatadorId, String)> {
    server
        .text_channels()
        .iter()
        .map(|(id, name)| (id.clone(), format!("#{}", session::display(name))))
        .collect()
}

pub(crate) fn menu(
    mut reply: Reply,
    mut items: Vec<(MatadorId, String)>,
    hint: &str,
    route: &str,
    page: usize,
) -> Reply {
    const SIZE: usize = 25;
    items.sort_by(|(a, x), (b, y)| x.cmp(y).then(a.as_str().cmp(b.as_str())));
    let pages = items.len().div_ceil(SIZE);
    if pages == 0 {
        return reply;
    }
    let page = page.min(pages - 1);
    let choices = items
        .iter()
        .enumerate()
        .skip(page * SIZE)
        .take(SIZE)
        .map(|(i, (id, name))| {
            let mut label: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
            if label.trim().is_empty()
                || label != *name
                || (i > 0 && items[i - 1].1 == *name)
                || items.get(i + 1).is_some_and(|(_, n)| n == name)
            {
                label.push_str(&format!(" · {id}"));
            }
            MenuChoice::new(id.as_str(), label).expect("bounded picker option")
        })
        .collect();
    let menu = Menu::new(
        ui::component(&format!("{route}:{page}")),
        Some(hint.into()),
        choices,
    )
    .expect("picker page");
    if page > 0 {
        reply = reply.with_button(ui::button(
            &format!("{route}:{}", page - 1),
            tr("Previous", "Precedente"),
        ));
    }
    if page + 1 < pages {
        reply = reply.with_button(ui::button(
            &format!("{route}:{}", page + 1),
            tr("Next", "Avanti"),
        ));
    }
    reply.with_menu(menu)
}
