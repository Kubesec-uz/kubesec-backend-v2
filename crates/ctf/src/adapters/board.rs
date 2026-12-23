//! The scoreboard of an event, computed from its rows (step 20 contract, 3.5): every solver of a
//! challenge gets the value the challenge has now, hints cost points, and ties go to the earlier
//! last solve. A cutoff gives the board as it was at that moment (the freeze).

use std::collections::{HashMap, HashSet};

use time::OffsetDateTime;
use uuid::Uuid;

use super::db::{EventChallengeRow, ParticipantRow, SolveRow, TeamRow, UnlockRow};
use crate::domain::{ScorerKind, Scoring, board_value};

/// The rows a board is computed from.
#[derive(Debug, Clone, Copy)]
pub(crate) struct BoardInput<'a> {
    /// A team event: teams score, else participants.
    pub teams_mode: bool,
    pub challenges: &'a [EventChallengeRow],
    pub participants: &'a [ParticipantRow],
    pub teams: &'a [TeamRow],
    pub solves: &'a [SolveRow],
    pub unlocks: &'a [UnlockRow],
    /// Only what happened before this moment counts.
    pub cutoff: Option<OffsetDateTime>,
}

/// One scorer's line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BoardRow {
    /// The participant's or the team's id.
    pub id: Uuid,
    pub kind: ScorerKind,
    /// A team's name (participants are named by the accounts module).
    pub team_name: Option<String>,
    pub points: i64,
    pub solves: u32,
    pub last_solve: Option<OffsetDateTime>,
    pub first_bloods: u32,
    pub hint_cost: i64,
    pub disqualified: bool,
    pub reason: Option<String>,
}

impl BoardInput<'_> {
    fn before_cutoff(&self, at: OffsetDateTime) -> bool {
        self.cutoff.is_none_or(|cutoff| at < cutoff)
    }

    /// The scorers that are disqualified.
    fn disqualified(&self) -> HashSet<Uuid> {
        if self.teams_mode {
            self.teams
                .iter()
                .filter(|team| team.disqualified_at.is_some())
                .map(|team| team.id)
                .collect()
        } else {
            self.participants
                .iter()
                .filter(|p| p.disqualified_at.is_some())
                .map(|p| p.user_id)
                .collect()
        }
    }

    /// Solves of each challenge by scorers that are not disqualified.
    pub(crate) fn solve_counts(&self) -> HashMap<Uuid, i64> {
        let out = self.disqualified();
        let mut counts = HashMap::new();
        for solve in self.solves {
            if self.before_cutoff(solve.solved_at) && !out.contains(&solve.scorer_id) {
                *counts.entry(solve.challenge_id).or_insert(0) += 1;
            }
        }
        counts
    }

    /// What each challenge is worth on the board now.
    pub(crate) fn values(&self) -> HashMap<Uuid, i32> {
        let counts = self.solve_counts();
        self.challenges
            .iter()
            .map(|c| {
                let scoring = c.scoring.parse().unwrap_or(Scoring::Static);
                let solves = counts.get(&c.id).copied().unwrap_or(0);
                (
                    c.id,
                    board_value(scoring, c.points, c.min_points, c.decay, solves),
                )
            })
            .collect()
    }

    /// The board: scorers in good standing by points, then by the earlier last solve; the
    /// disqualified ones after them. A hidden challenge gives no points.
    pub(crate) fn rows(&self) -> Vec<BoardRow> {
        let values = self.values();
        let visible: HashSet<Uuid> = self
            .challenges
            .iter()
            .filter(|c| !c.hidden)
            .map(|c| c.id)
            .collect();
        let mut rows: HashMap<Uuid, BoardRow> = if self.teams_mode {
            self.teams
                .iter()
                .map(|team| {
                    let row = BoardRow {
                        id: team.id,
                        kind: ScorerKind::Team,
                        team_name: Some(team.name.clone()),
                        points: 0,
                        solves: 0,
                        last_solve: None,
                        first_bloods: 0,
                        hint_cost: 0,
                        disqualified: team.disqualified_at.is_some(),
                        reason: team.disqualified_reason.clone(),
                    };
                    (team.id, row)
                })
                .collect()
        } else {
            self.participants
                .iter()
                .map(|p| {
                    let row = BoardRow {
                        id: p.user_id,
                        kind: ScorerKind::User,
                        team_name: None,
                        points: 0,
                        solves: 0,
                        last_solve: None,
                        first_bloods: 0,
                        hint_cost: 0,
                        disqualified: p.disqualified_at.is_some(),
                        reason: p.disqualified_reason.clone(),
                    };
                    (p.user_id, row)
                })
                .collect()
        };
        for solve in self.solves {
            if !self.before_cutoff(solve.solved_at) || !visible.contains(&solve.challenge_id) {
                continue;
            }
            let Some(row) = rows.get_mut(&solve.scorer_id) else {
                continue;
            };
            row.points += i64::from(values.get(&solve.challenge_id).copied().unwrap_or(0));
            row.solves += 1;
            row.first_bloods += u32::from(solve.first_blood);
            row.last_solve = row.last_solve.max(Some(solve.solved_at));
        }
        for unlock in self.unlocks {
            if !self.before_cutoff(unlock.unlocked_at) {
                continue;
            }
            if let Some(row) = rows.get_mut(&unlock.scorer_id) {
                row.points -= i64::from(unlock.cost);
                row.hint_cost += i64::from(unlock.cost);
            }
        }
        let mut rows: Vec<BoardRow> = rows.into_values().collect();
        rows.sort_by(|a, b| {
            a.disqualified
                .cmp(&b.disqualified)
                .then(b.points.cmp(&a.points))
                // The earlier last solve first; a scorer without solves after those with.
                .then_with(|| match (a.last_solve, b.last_solve) {
                    (Some(x), Some(y)) => x.cmp(&y),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                })
                .then(a.team_name.cmp(&b.team_name))
                .then(a.id.cmp(&b.id))
        });
        rows
    }
}

#[cfg(test)]
mod tests {
    use time::macros::datetime;

    use super::*;

    fn challenge(n: u128, scoring: &str, hidden: bool) -> EventChallengeRow {
        EventChallengeRow {
            id: Uuid::from_u128(n),
            slug: format!("c{n}"),
            title: format!("C{n}"),
            kind: "static".to_owned(),
            category: "misc".to_owned(),
            difficulty: "easy".to_owned(),
            status: "published".to_owned(),
            tags: Vec::new(),
            scoring: scoring.to_owned(),
            points: 500,
            min_points: 100,
            decay: 10,
            hidden,
        }
    }

    fn participant(n: u128, disqualified: bool) -> ParticipantRow {
        ParticipantRow {
            user_id: Uuid::from_u128(n),
            team_id: None,
            disqualified_at: disqualified.then_some(datetime!(2026-01-01 0:00 UTC)),
            disqualified_reason: disqualified.then(|| "x".to_owned()),
        }
    }

    fn solve(challenge: u128, scorer: u128, minute: u8, first: bool) -> SolveRow {
        SolveRow {
            challenge_id: Uuid::from_u128(challenge),
            scorer_id: Uuid::from_u128(scorer),
            solved_at: datetime!(2026-01-10 10:00 UTC) + time::Duration::minutes(i64::from(minute)),
            first_blood: first,
        }
    }

    #[test]
    fn everyone_gets_the_current_value_and_ties_go_to_the_earlier_solver() {
        let challenges = [
            challenge(1, "dynamic", false),
            challenge(2, "static", false),
        ];
        let participants = [
            participant(11, false),
            participant(12, false),
            participant(13, false),
            participant(14, true),
        ];
        let solves = [
            solve(1, 11, 1, true),
            solve(1, 12, 5, false),
            solve(2, 12, 6, true),
            solve(2, 11, 9, false),
            solve(1, 14, 10, false),
        ];
        let unlocks = [UnlockRow {
            hint_id: Uuid::from_u128(99),
            scorer_id: Uuid::from_u128(12),
            cost: 50,
            unlocked_at: datetime!(2026-01-10 10:02 UTC),
        }];
        let input = BoardInput {
            teams_mode: false,
            challenges: &challenges,
            participants: &participants,
            teams: &[],
            solves: &solves,
            unlocks: &unlocks,
            cutoff: None,
        };
        // Two scorers in good standing solved the dynamic one: it is worth f(1) = 496.
        assert_eq!(input.solve_counts()[&Uuid::from_u128(1)], 2);
        assert_eq!(input.values()[&Uuid::from_u128(1)], 496);
        let rows = input.rows();
        let line: Vec<(u128, i64, u32, bool)> = rows
            .iter()
            .map(|r| (r.id.as_u128(), r.points, r.solves, r.disqualified))
            .collect();
        assert_eq!(
            line,
            vec![
                (11, 996, 2, false),
                (12, 946, 2, false),
                (13, 0, 0, false),
                (14, 496, 1, true)
            ]
        );
        assert_eq!(rows[0].first_bloods, 1);
        assert_eq!(rows[1].hint_cost, 50);

        // At the freeze (10:06) only what happened before counts.
        let frozen = BoardInput {
            cutoff: Some(datetime!(2026-01-10 10:06 UTC)),
            ..input
        };
        let line: Vec<(u128, i64)> = frozen
            .rows()
            .iter()
            .map(|r| (r.id.as_u128(), r.points))
            .collect();
        assert_eq!(line, vec![(11, 496), (12, 446), (13, 0), (14, 0)]);
    }

    #[test]
    fn equal_points_are_ordered_by_the_last_solve_and_hidden_challenges_give_nothing() {
        let challenges = [challenge(1, "static", false), challenge(2, "static", true)];
        let participants = [participant(11, false), participant(12, false)];
        let solves = [
            solve(1, 12, 3, true),
            solve(1, 11, 8, false),
            solve(2, 11, 1, true),
        ];
        let input = BoardInput {
            teams_mode: false,
            challenges: &challenges,
            participants: &participants,
            teams: &[],
            solves: &solves,
            unlocks: &[],
            cutoff: None,
        };
        let rows = input.rows();
        assert_eq!(rows[0].id.as_u128(), 12);
        assert_eq!((rows[1].points, rows[1].solves), (500, 1));
    }
}
