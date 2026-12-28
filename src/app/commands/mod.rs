pub mod about;
pub mod ping;

use crate::matador::commands::CommandDefinition;

pub fn definitions() -> [CommandDefinition; 2] {
    [ping::definition(), about::definition()]
}
