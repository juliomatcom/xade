//! The figures the Usage window shows, worked out from the stored rows for one period and
//! provider. No drawing here.

use std::collections::HashMap;
use std::hash::Hash;

use xade_core::{ProviderId, WorkspaceId};
use xade_store::UsageReport;

/// Providers in the order their parts stack: neighbours stay apart for color-blind readers.
pub const ORDER: [ProviderId; 7] = [
    ProviderId::Antigravity,
    ProviderId::Claude,
    ProviderId::Codex,
    ProviderId::OpenCode,
    ProviderId::Copilot,
    ProviderId::Local,
    ProviderId::Grok,
];

/// Days read from the store: the longest period and the one before it.
pub const LOADED_DAYS: u32 = 2 * 365;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Period {
    Week,
    #[default]
    Month,
    Quarter,
    Year,
}

impl Period {
    pub const ALL: [Period; 4] = [Period::Week, Period::Month, Period::Quarter, Period::Year];

    pub fn days(self) -> i64 {
        match self {
            Period::Week => 7,
            Period::Month => 30,
            Period::Quarter => 90,
            Period::Year => 365,
        }
    }

    /// Days per column of a chart.
    fn bin_days(self) -> i64 {
        match self {
            Period::Year => 7,
            _ => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Totals {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    /// Cache reads and all input of the turns whose input is whole.
    cache_share: (u64, u64),
    pub cost: f64,
    pub costed_turns: u64,
    pub prompts: u64,
    pub tool_calls: u64,
}

impl Totals {
    /// Input and output; cache reads would drown them.
    pub fn tokens(&self) -> u64 {
        self.input + self.output
    }

    /// Share of the input read from the cache, 0 to 1; `None` without input.
    pub fn cache_share(&self) -> Option<f64> {
        let (read, all) = self.cache_share;
        (all > 0).then(|| read as f64 / all as f64)
    }

    /// `None` when no turn had a cost.
    pub fn known_cost(&self) -> Option<f64> {
        (self.costed_turns > 0).then_some(self.cost)
    }
}

/// One column of a chart.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bin {
    pub first_day: i64,
    pub last_day: i64,
    /// Tokens by provider, in `ORDER`.
    pub tokens: [u64; ORDER.len()],
    /// Cost by provider, in `ORDER`.
    pub cost: [f64; ORDER.len()],
    pub estimated: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorkspaceUse {
    pub totals: Totals,
    /// Tokens by provider, in `ORDER`.
    pub tokens: [u64; ORDER.len()],
    pub last_day: i64,
}

#[derive(Default)]
pub struct Summary {
    pub today: i64,
    pub totals: Totals,
    /// The period of the same length just before.
    pub previous: Totals,
    /// Whether turns were already recorded one by one all through `previous`.
    pub previous_tracked: bool,
    /// First day with a recorded turn, of any provider.
    pub tracked_since: Option<i64>,
    pub bins: Vec<Bin>,
    /// Most tokens first, like the two below.
    pub providers: Vec<(ProviderId, Totals)>,
    pub models: Vec<((ProviderId, String), Totals)>,
    pub workspaces: Vec<(WorkspaceId, WorkspaceUse)>,
    /// Prompts by day, over everything loaded.
    pub prompts: HashMap<i64, u64>,
    /// Prompts by weekday (Monday first) and hour.
    pub hours: [[u64; 24]; 7],
    pub active_days: usize,
    pub costed_days: usize,
    pub top_cost_day: Option<(i64, f64)>,
    pub busiest_day: Option<(i64, u64)>,
    /// Days in a row with a prompt, up to today or yesterday.
    pub streak: i64,
    pub longest_streak: i64,
}

/// Monday is 0. Day 0, 1970-01-01, was a Thursday.
pub fn weekday(day: i64) -> usize {
    (day + 3).rem_euclid(7) as usize
}

pub fn slot(provider: ProviderId) -> usize {
    ORDER.iter().position(|p| *p == provider).unwrap_or(0)
}

/// Providers with any stored usage, in `ORDER`.
pub fn used_providers(report: &UsageReport) -> Vec<ProviderId> {
    ORDER
        .into_iter()
        .filter(|p| {
            report.turns.iter().any(|r| r.provider == *p)
                || report.activity.iter().any(|r| r.provider == *p)
        })
        .collect()
}

pub fn summarize(
    report: &UsageReport,
    period: Period,
    provider: Option<ProviderId>,
    today: i64,
) -> Summary {
    let first = today - period.days() + 1;
    let before = first - period.days();
    let wanted = |p: ProviderId| provider.is_none_or(|only| only == p);

    let mut s = Summary {
        today,
        tracked_since: report
            .turns
            .iter()
            .filter(|r| !r.estimated)
            .map(|r| r.day)
            .min(),
        ..Summary::default()
    };
    s.previous_tracked = s.tracked_since.is_some_and(|day| day <= before);
    // Counted back from today: the last column is always whole, the first may be cut short.
    let bin_days = period.bin_days();
    let bin_count = (period.days() + bin_days - 1) / bin_days;
    s.bins = (0..bin_count)
        .map(|i| {
            let last_day = today - (bin_count - 1 - i) * bin_days;
            Bin {
                first_day: (last_day - bin_days + 1).max(first),
                last_day,
                ..Bin::default()
            }
        })
        .collect();

    let mut providers: HashMap<ProviderId, Totals> = HashMap::new();
    let mut models: HashMap<(ProviderId, String), Totals> = HashMap::new();
    let mut workspaces: HashMap<WorkspaceId, WorkspaceUse> = HashMap::new();
    let mut day_cost: HashMap<i64, f64> = HashMap::new();

    for r in report.turns.iter().filter(|r| wanted(r.provider)) {
        let add = |t: &mut Totals| {
            t.input += r.input_tokens;
            t.output += r.output_tokens;
            t.cache_read += r.cache_read_tokens;
            // Older Claude turns were stored without their cache writes.
            if !(r.estimated && r.provider == ProviderId::Claude) {
                t.cache_share.0 += r.cache_read_tokens;
                t.cache_share.1 += r.input_tokens + r.cache_read_tokens;
            }
            t.cost += r.cost_usd;
            t.costed_turns += r.costed_turns;
        };
        if (before..first).contains(&r.day) {
            add(&mut s.previous);
        }
        if !(first..=today).contains(&r.day) {
            continue;
        }
        let tokens = r.input_tokens + r.output_tokens;
        add(&mut s.totals);
        add(providers.entry(r.provider).or_default());
        add(models.entry((r.provider, r.model.clone())).or_default());
        let w = workspaces.entry(r.workspace).or_default();
        add(&mut w.totals);
        w.tokens[slot(r.provider)] += tokens;
        w.last_day = w.last_day.max(r.day);
        if r.costed_turns > 0 {
            *day_cost.entry(r.day).or_default() += r.cost_usd;
        }
        if let Some(bin) = s.bins.iter_mut().find(|b| r.day <= b.last_day) {
            bin.tokens[slot(r.provider)] += tokens;
            bin.cost[slot(r.provider)] += r.cost_usd;
            bin.estimated |= r.estimated;
        }
    }

    let mut period_prompts: HashMap<i64, u64> = HashMap::new();
    for r in report.activity.iter().filter(|r| wanted(r.provider)) {
        if r.prompts > 0 {
            *s.prompts.entry(r.day).or_default() += r.prompts;
        }
        let add = |t: &mut Totals| {
            t.prompts += r.prompts;
            t.tool_calls += r.tool_calls;
        };
        if (before..first).contains(&r.day) {
            add(&mut s.previous);
        }
        if !(first..=today).contains(&r.day) {
            continue;
        }
        add(&mut s.totals);
        add(providers.entry(r.provider).or_default());
        let w = workspaces.entry(r.workspace).or_default();
        add(&mut w.totals);
        w.last_day = w.last_day.max(r.day);
        s.hours[weekday(r.day)][usize::from(r.hour.min(23))] += r.prompts;
        if r.prompts > 0 {
            *period_prompts.entry(r.day).or_default() += r.prompts;
        }
    }

    s.active_days = period_prompts.len();
    s.busiest_day = period_prompts.into_iter().max_by_key(|&(day, n)| (n, day));
    s.costed_days = day_cost.len();
    s.top_cost_day = day_cost
        .into_iter()
        .max_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    (s.streak, s.longest_streak) = streaks(&s.prompts, today);
    s.providers = ranked(providers, |t| *t, |p| slot(*p));
    s.models = ranked(models, |t| *t, |(p, model)| (slot(*p), model.clone()));
    s.workspaces = ranked(workspaces, |w| w.totals, |id| id.0);
    s
}

/// Most tokens first, then most prompts. Ties go by `tie`, so rows keep their place when the
/// figures are read again.
fn ranked<K: Eq + Hash, V, T: Ord>(
    map: HashMap<K, V>,
    totals: impl Fn(&V) -> Totals,
    tie: impl Fn(&K) -> T,
) -> Vec<(K, V)> {
    let mut rows: Vec<(K, V)> = map.into_iter().collect();
    rows.sort_by_key(|(k, v)| {
        let t = totals(v);
        (std::cmp::Reverse((t.tokens(), t.prompts)), tie(k))
    });
    rows
}

/// The current and the longest run of days with a prompt. A day without one yet does not end the
/// current run.
fn streaks(prompts: &HashMap<i64, u64>, today: i64) -> (i64, i64) {
    let mut days: Vec<i64> = prompts.keys().copied().collect();
    days.sort_unstable();
    let (mut run, mut longest, mut last) = (0, 0, None);
    for day in days {
        run = if last == Some(day - 1) { run + 1 } else { 1 };
        longest = longest.max(run);
        last = Some(day);
    }
    let current = if last.is_some_and(|day| day >= today - 1) {
        run
    } else {
        0
    };
    (current, longest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use xade_store::{ActivityRow, TurnRow};

    const TODAY: i64 = 20_000;

    fn turn(day: i64, provider: ProviderId, workspace: WorkspaceId, tokens: u64) -> TurnRow {
        TurnRow {
            day,
            provider,
            workspace,
            model: "m".into(),
            turns: 1,
            input_tokens: tokens,
            output_tokens: 0,
            cache_read_tokens: tokens * 3,
            cost_usd: 0.0,
            costed_turns: 0,
            estimated: false,
        }
    }

    fn prompts(day: i64, hour: u8, n: u64) -> ActivityRow {
        ActivityRow {
            day,
            hour,
            provider: ProviderId::Claude,
            workspace: WorkspaceId::new(),
            prompts: n,
            tool_calls: 2 * n,
        }
    }

    #[test]
    fn a_period_ends_today_and_compares_with_the_one_before() {
        let w = WorkspaceId::new();
        let report = UsageReport {
            turns: [0, 6, 7, 13, 14]
                .map(|ago| turn(TODAY - ago, ProviderId::Claude, w, 10))
                .to_vec(),
            ..Default::default()
        };
        let s = summarize(&report, Period::Week, None, TODAY);
        assert_eq!(s.totals.tokens(), 20);
        assert_eq!(s.previous.tokens(), 20);
        assert_eq!(s.totals.cache_share(), Some(0.75));
        assert_eq!(s.bins.len(), 7);
        assert_eq!(s.bins[0].tokens[slot(ProviderId::Claude)], 10);
        assert_eq!(s.bins[6].tokens[slot(ProviderId::Claude)], 10);
        assert!(s.previous_tracked);
        assert!(!summarize(&report, Period::Month, None, TODAY).previous_tracked);
    }

    #[test]
    fn a_year_is_charted_in_weeks_ending_today() {
        let report = UsageReport {
            turns: vec![
                turn(TODAY, ProviderId::Codex, WorkspaceId::new(), 1),
                turn(TODAY - 6, ProviderId::Codex, WorkspaceId::new(), 2),
                turn(TODAY - 7, ProviderId::Codex, WorkspaceId::new(), 4),
            ],
            ..Default::default()
        };
        let s = summarize(&report, Period::Year, None, TODAY);
        let codex = slot(ProviderId::Codex);
        let [.., before, last] = s.bins.as_slice() else {
            panic!("no bins")
        };
        assert_eq!((before.tokens[codex], last.tokens[codex]), (4, 3));
        assert_eq!((last.first_day, last.last_day), (TODAY - 6, TODAY));
    }

    #[test]
    fn every_day_of_a_period_is_in_exactly_one_column() {
        for period in Period::ALL {
            let first = TODAY - period.days() + 1;
            let report = UsageReport {
                turns: (first - 1..=TODAY)
                    .map(|day| turn(day, ProviderId::Claude, WorkspaceId::new(), 1))
                    .collect(),
                ..Default::default()
            };
            let s = summarize(&report, period, None, TODAY);
            assert_eq!(s.bins[0].first_day, first);
            assert!(s
                .bins
                .windows(2)
                .all(|w| w[0].last_day + 1 == w[1].first_day));
            let charted: u64 = s.bins.iter().flat_map(|b| b.tokens).sum();
            assert_eq!(charted, s.totals.tokens());
            assert_eq!(charted, period.days() as u64);
        }
    }

    #[test]
    fn ties_keep_one_order() {
        let mut turns: Vec<TurnRow> = (0..20)
            .map(|i| {
                let mut t = turn(
                    TODAY - i % 5,
                    ORDER[i as usize % ORDER.len()],
                    WorkspaceId::new(),
                    10,
                );
                t.model = format!("m{i:02}");
                (t.cost_usd, t.costed_turns) = (1.0, 1);
                t
            })
            .collect();
        let order = |turns: &[TurnRow]| {
            let report = UsageReport {
                turns: turns.to_vec(),
                ..Default::default()
            };
            let s = summarize(&report, Period::Week, None, TODAY);
            let models: Vec<_> = s.models.into_iter().map(|(k, _)| k.1).collect();
            let workspaces: Vec<_> = s.workspaces.into_iter().map(|(k, _)| k).collect();
            let providers: Vec<_> = s.providers.into_iter().map(|(k, _)| k).collect();
            (models, workspaces, providers, s.top_cost_day)
        };
        let before = order(&turns);
        assert_eq!(before.3, Some((TODAY, 4.0)));
        turns.reverse();
        assert_eq!(order(&turns), before);
    }

    #[test]
    fn a_provider_filter_applies_to_every_breakdown() {
        let (a, b) = (WorkspaceId::new(), WorkspaceId::new());
        let report = UsageReport {
            turns: vec![
                turn(TODAY, ProviderId::Claude, a, 10),
                turn(TODAY, ProviderId::Codex, a, 5),
                turn(TODAY, ProviderId::Codex, b, 50),
            ],
            activity: vec![prompts(TODAY, 9, 3)],
            ..Default::default()
        };
        let all = summarize(&report, Period::Week, None, TODAY);
        assert_eq!(all.providers[0].0, ProviderId::Codex);
        assert_eq!(all.workspaces[0].0, b);
        let claude = summarize(&report, Period::Week, Some(ProviderId::Claude), TODAY);
        assert_eq!(claude.totals.tokens(), 10);
        assert_eq!(claude.totals.prompts, 3);
        assert_eq!(claude.providers.len(), 1);
        let codex = summarize(&report, Period::Week, Some(ProviderId::Codex), TODAY);
        assert_eq!(codex.totals.prompts, 0);
        assert_eq!(codex.workspaces.len(), 2);
        assert_eq!(
            used_providers(&report),
            [ProviderId::Claude, ProviderId::Codex]
        );
    }

    #[test]
    fn a_cost_nobody_reported_is_unknown_not_zero() {
        let w = WorkspaceId::new();
        let mut priced = turn(TODAY - 1, ProviderId::Claude, w, 1);
        priced.cost_usd = 2.5;
        priced.costed_turns = 1;
        let report = UsageReport {
            turns: vec![priced, turn(TODAY, ProviderId::Codex, w, 1)],
            ..Default::default()
        };
        let s = summarize(&report, Period::Week, None, TODAY);
        assert_eq!(s.totals.known_cost(), Some(2.5));
        assert_eq!(s.costed_days, 1);
        assert_eq!(s.top_cost_day, Some((TODAY - 1, 2.5)));
        assert_eq!(s.bins[5].cost[slot(ProviderId::Claude)], 2.5);
        assert_eq!(s.bins[5].cost.iter().sum::<f64>(), 2.5);
        let codex = summarize(&report, Period::Week, Some(ProviderId::Codex), TODAY);
        assert_eq!(codex.totals.known_cost(), None);
    }

    #[test]
    fn claude_estimates_stay_out_of_the_cache_share() {
        let w = WorkspaceId::new();
        let mut old = turn(TODAY - 1, ProviderId::Claude, w, 1);
        (old.cache_read_tokens, old.estimated) = (1_000, true);
        let mut report = UsageReport {
            turns: vec![old],
            ..Default::default()
        };
        let s = summarize(&report, Period::Week, None, TODAY);
        assert_eq!((s.totals.cache_read, s.totals.cache_share()), (1_000, None));
        report.turns.push(turn(TODAY, ProviderId::Claude, w, 10));
        let s = summarize(&report, Period::Week, None, TODAY);
        assert_eq!(s.totals.cache_share(), Some(0.75));
    }

    #[test]
    fn streaks_survive_a_day_that_has_not_started() {
        let days = |list: &[i64]| list.iter().map(|d| (*d, 1)).collect::<HashMap<_, _>>();
        assert_eq!(streaks(&days(&[]), 10), (0, 0));
        assert_eq!(streaks(&days(&[1, 2, 3, 8, 9]), 10), (2, 3));
        assert_eq!(streaks(&days(&[1, 2, 3, 8]), 10), (0, 3));
    }

    #[test]
    fn prompts_land_on_their_weekday_and_hour() {
        // 1970-01-05 was a Monday.
        assert_eq!((weekday(0), weekday(4), weekday(10)), (3, 0, 6));
        let report = UsageReport {
            activity: vec![prompts(TODAY, 9, 3), prompts(TODAY - 1, 9, 5)],
            ..Default::default()
        };
        let s = summarize(&report, Period::Week, None, TODAY);
        assert_eq!(s.hours[weekday(TODAY)][9], 3);
        assert_eq!(s.busiest_day, Some((TODAY - 1, 5)));
        assert_eq!((s.active_days, s.totals.tool_calls), (2, 16));
    }
}
