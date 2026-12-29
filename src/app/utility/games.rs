use rand::seq::SliceRandom;
use torero::components::Card;
use torero::{Context, Reply};

use super::{OPEN, options, tr, ui};

fn back(reply: Reply) -> Reply {
    reply.with_button(ui::button(OPEN, tr("← Utility", "← Strumenti")))
}

pub(super) fn coin() -> Reply {
    let side = if rand::random() {
        tr("Heads", "Testa")
    } else {
        tr("Tails", "Croce")
    };
    back(
        ui::note(tr("Coin toss", "Lancio della moneta"), side)
            .with_button(ui::primary("coin-again", tr("Flip again", "Rilancia"))),
    )
}

const MOVES: [&str; 3] = ["rock", "paper", "scissors"];

fn outcome(player: usize, bot: usize) -> &'static str {
    match (player + 3 - bot) % 3 {
        0 => tr("Draw", "Pareggio"),
        1 => tr("You win!", "Hai vinto!"),
        _ => tr("I win!", "Ho vinto io!"),
    }
}

pub(super) fn round(choice: Option<&str>) -> Reply {
    let labels = [
        tr("Rock", "Sasso"),
        tr("Paper", "Carta"),
        tr("Scissors", "Forbici"),
    ];
    let mut reply = if let Some(player) = MOVES.iter().position(|m| Some(*m) == choice) {
        let bot = rand::random_range(0..MOVES.len());
        ui::private(
            Card::new()
                .title(outcome(player, bot))
                .field(tr("You", "Tu"), labels[player])
                .field("Quesadilla", labels[bot]),
        )
    } else {
        ui::note(
            tr("Rock, paper, scissors", "Morra cinese"),
            tr("Choose your move.", "Scegli la tua mossa."),
        )
    };
    for (id, label) in MOVES.into_iter().zip(labels) {
        reply = reply.with_button(ui::button(&format!("play-rps:{id}"), label));
    }
    back(reply)
}

fn split(names: &str, count: f64) -> Option<Vec<Vec<&str>>> {
    let mut people = options(names, 24, 32)?;
    if !(2.0..=6.0).contains(&count) || count.fract() != 0.0 || count as usize > people.len() {
        return None;
    }
    let count = count as usize;
    people.shuffle(&mut rand::rng());
    let mut groups = vec![Vec::new(); count];
    for (i, name) in people.into_iter().enumerate() {
        groups[i % count].push(name);
    }
    Some(groups)
}

pub(super) fn teams(ctx: &Context) -> Reply {
    let names = ctx.text_option("names").unwrap_or_default();
    let count = ctx
        .number_option("count")
        .or_else(|| ctx.text_option("count")?.parse::<u8>().ok().map(f64::from));
    let count = if ctx.event().options.get("count").is_some() {
        count
    } else {
        Some(2.0)
    };
    let Some(groups) = count.and_then(|n| split(names, n)) else {
        return ui::note(
            tr("Check the teams", "Controlla le squadre"),
            tr(
                "Enter 2–24 distinct names separated by commas (32 characters each, no mentions). Choose 2–6 teams, at most one per player.",
                "Inserisci da 2 a 24 nomi diversi separati da virgole (massimo 32 caratteri, senza menzioni). Scegli da 2 a 6 squadre, non più dei partecipanti.",
            ),
        );
    };
    let mut card = Card::new().title(tr("Random teams", "Squadre casuali"));
    for (i, group) in groups.iter().enumerate() {
        card = card.field(
            format!("{} {}", tr("Team", "Squadra"), i + 1),
            group.join(" · "),
        );
    }
    back(ui::private(card))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_player_appears_once_and_sizes_differ_by_at_most_one() {
        for n in 2..=24 {
            let players: Vec<_> = (1..=n).map(|i| format!("P{i:02}")).collect();
            let input = players.join("、");
            for count in 2..=n.min(6) {
                let teams = split(&input, count as f64).unwrap();
                assert_eq!(teams.len(), count);
                assert!(
                    teams
                        .iter()
                        .all(|t| (n / count..=n.div_ceil(count)).contains(&t.len()))
                );
                let mut all: Vec<_> = teams.into_iter().flatten().collect();
                all.sort_unstable();
                assert_eq!(all, players);
            }
        }
    }

    #[test]
    fn game_has_three_draws_and_symmetric_results() {
        for (player, bot) in [(0, 2), (1, 0), (2, 1)] {
            assert_eq!(outcome(player, bot), "You win!");
            assert_eq!(outcome(bot, player), "I win!");
            assert_eq!(outcome(player, player), "Draw");
        }
    }
}
