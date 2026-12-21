//! Safe game selection. Pure functions keep the fail-safes easy to test offline.
//!
//! Rules, in order:
//! 1. A blacklisted app is always skipped.
//! 2. A whitelisted app is always kept, except when it is also blacklisted.
//! 3. A low-playtime game (refund risk) is skipped when `skip_refundable` is on.
//! 4. In cards mode a game with zero remaining drops is skipped, and games with unknown
//!    counts are skipped only when `skip_unknown_drops` is on.

use serde::Serialize;

use crate::config::Settings;
use crate::idle::IdleMode;
use crate::model::{Game, REFUND_PLAYTIME_MINUTES};

/// Why a game was left out of an idle session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipReason {
    Blacklisted,
    RefundWindow,
    NoDropsRemaining,
    UnknownDrops,
}

impl SkipReason {
    pub fn label(self) -> &'static str {
        match self {
            Self::Blacklisted => "blacklisted",
            Self::RefundWindow => "low playtime (refund risk)",
            Self::NoDropsRemaining => "no card drops remaining",
            Self::UnknownDrops => "drop count unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SkippedGame {
    pub app_id: u32,
    pub name: String,
    pub reason: SkipReason,
    pub detail: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SelectionReport {
    pub selected: Vec<u32>,
    pub skipped: Vec<SkippedGame>,
}

impl SelectionReport {
    pub fn skipped_summary(&self) -> String {
        self.skipped
            .iter()
            .map(|item| {
                format!(
                    "{} {}: {} ({})",
                    item.app_id,
                    item.name,
                    item.reason.label(),
                    item.detail
                )
            })
            .collect::<Vec<_>>()
            .join("; ")
    }
}

/// Applies the fail-safes in order and keeps the input order for selected apps.
pub fn select_apps(games: &[Game], mode: IdleMode, settings: &Settings) -> SelectionReport {
    let mut report = SelectionReport::default();
    for game in games {
        let whitelisted = settings.whitelist.contains(&game.app_id);
        if settings.blacklist.contains(&game.app_id) {
            report.skipped.push(SkippedGame {
                app_id: game.app_id,
                name: game.name.clone(),
                reason: SkipReason::Blacklisted,
                detail: "listed in the blacklist".to_string(),
            });
            continue;
        }
        if whitelisted {
            report.selected.push(game.app_id);
            continue;
        }
        if settings.skip_refundable && game.refund_risk() {
            report.skipped.push(SkippedGame {
                app_id: game.app_id,
                name: game.name.clone(),
                reason: SkipReason::RefundWindow,
                detail: format!(
                    "{} minutes played, under {REFUND_PLAYTIME_MINUTES}; add to the whitelist to force",
                    game.playtime_minutes.unwrap_or(0)
                ),
            });
            continue;
        }
        if mode == IdleMode::Cards {
            if game.card_drops_drained() {
                report.skipped.push(SkippedGame {
                    app_id: game.app_id,
                    name: game.name.clone(),
                    reason: SkipReason::NoDropsRemaining,
                    detail: "Steam reports 0 card drops remaining".to_string(),
                });
                continue;
            }
            if settings.skip_unknown_drops && game.remaining_drops.is_none() {
                report.skipped.push(SkippedGame {
                    app_id: game.app_id,
                    name: game.name.clone(),
                    reason: SkipReason::UnknownDrops,
                    detail: "no drop count from Steam; set a Steam Web API key".to_string(),
                });
                continue;
            }
        }
        report.selected.push(game.app_id);
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(app_id: u32, drops: Option<u32>, playtime: Option<u32>) -> Game {
        Game {
            client: crate::model::ClientKind::Steam,
            app_id,
            name: format!("Game {app_id}"),
            remaining_drops: drops,
            playtime_minutes: playtime,
        }
    }

    #[test]
    fn blacklist_wins_over_whitelist() {
        let settings = Settings {
            whitelist: vec![1],
            blacklist: vec![1],
            ..Settings::default()
        };
        let report = select_apps(&[game(1, Some(3), Some(500))], IdleMode::Cards, &settings);
        assert!(report.selected.is_empty());
        assert_eq!(report.skipped[0].reason, SkipReason::Blacklisted);
    }

    #[test]
    fn whitelist_overrides_refund_and_drop_checks() {
        let settings = Settings {
            whitelist: vec![7],
            skip_refundable: true,
            skip_unknown_drops: true,
            ..Settings::default()
        };
        for drops in [None, Some(0), Some(3)] {
            let report = select_apps(&[game(7, drops, Some(10))], IdleMode::Cards, &settings);
            assert_eq!(report.selected, vec![7]);
            assert!(report.skipped.is_empty());
        }
    }

    #[test]
    fn refund_guard_uses_two_hour_playtime_limit() {
        let settings = Settings::default();
        let report = select_apps(
            &[
                game(1, Some(3), Some(0)),
                game(2, Some(3), Some(119)),
                game(3, Some(3), Some(120)),
                game(4, Some(3), None),
            ],
            IdleMode::Cards,
            &settings,
        );
        assert_eq!(report.selected, vec![3, 4]);
        assert_eq!(report.skipped.len(), 2);
        assert!(report
            .skipped
            .iter()
            .all(|item| item.reason == SkipReason::RefundWindow));

        let relaxed = Settings {
            skip_refundable: false,
            ..Settings::default()
        };
        let report = select_apps(
            &[game(1, Some(3), Some(0)), game(2, Some(3), Some(119))],
            IdleMode::Cards,
            &relaxed,
        );
        assert_eq!(report.selected, vec![1, 2]);
    }

    #[test]
    fn cards_mode_skips_drained_and_optional_unknown_games() {
        let settings = Settings::default();
        let games = [
            game(1, Some(0), Some(500)),
            game(2, None, Some(500)),
            game(3, Some(2), Some(500)),
        ];
        let report = select_apps(&games, IdleMode::Cards, &settings);
        assert_eq!(report.selected, vec![2, 3]);
        assert_eq!(report.skipped[0].reason, SkipReason::NoDropsRemaining);

        let strict = Settings {
            skip_unknown_drops: true,
            ..Settings::default()
        };
        let report = select_apps(&games, IdleMode::Cards, &strict);
        assert_eq!(report.selected, vec![3]);
        assert_eq!(report.skipped.len(), 2);

        // Playtime mode ignores card drop data.
        let report = select_apps(&games, IdleMode::Playtime, &strict);
        assert_eq!(report.selected, vec![1, 2, 3]);
    }
}
