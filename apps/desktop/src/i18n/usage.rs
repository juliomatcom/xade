//! The words of the Usage window, with their English.

/// One field per text: `&'static str` when fixed, `fn` when built from values.
pub struct Strings {
    /// Tab, badge and app menu entry.
    pub title: &'static str,
    /// Heading inside the window; the tab right above already says `title`.
    pub heading: &'static str,
    /// Tooltip of the tab's close button.
    pub close: &'static str,
    /// Shown while the figures are read.
    pub loading: &'static str,
    /// The figures could not be read.
    pub error: fn(&str) -> String,
    /// No usage stored at all.
    pub empty: &'static str,
    /// Window tabs.
    pub tab_overview: &'static str,
    pub tab_cost: &'static str,
    pub tab_providers: &'static str,
    pub tab_workspaces: &'static str,
    pub tab_activity: &'static str,
    /// Period buttons: the last 7, 30 and 90 days, and year.
    pub week: &'static str,
    pub month: &'static str,
    pub quarter: &'static str,
    pub year: &'static str,
    /// Provider filter: no filter.
    pub all_providers: &'static str,
    /// Short month names, January first.
    pub months: [&'static str; 12],
    /// Short weekday names, Monday first.
    pub weekdays: [&'static str; 7],
    /// A day from its short month name and number.
    pub date: fn(&str, u32) -> String,
    /// Card: cost.
    pub cost: &'static str,
    /// Under the cost: it is an estimate, not money charged.
    pub cost_not_a_bill: &'static str,
    /// In place of a cost no provider reported.
    pub not_reported: &'static str,
    /// Card: input and output tokens.
    pub tokens: &'static str,
    /// Card: prompts sent.
    pub prompts: &'static str,
    /// Card: days with a prompt.
    pub active_days: &'static str,
    /// Days with a prompt, out of the days of the period.
    pub days_of: fn(usize, i64) -> String,
    /// Change against the period before, as a signed percentage.
    pub vs_previous: fn(i64) -> String,
    /// Chart headings.
    pub tokens_per_day: &'static str,
    pub tokens_per_week: &'static str,
    pub cost_per_day: &'static str,
    pub cost_per_week: &'static str,
    pub cost_by_provider: &'static str,
    /// Under the legend when some columns are estimates.
    pub estimated_note: &'static str,
    /// Marks an estimated column in its tooltip.
    pub estimated: &'static str,
    pub by_provider: &'static str,
    pub by_model: &'static str,
    pub cache_by_provider: &'static str,
    pub by_workspace: &'static str,
    /// Slice of a pie that joins the smallest ones.
    pub other: &'static str,
    /// Calendar headings.
    pub prompts_5_weeks: &'static str,
    pub prompts_26_weeks: &'static str,
    /// Cards of the Cost tab.
    pub per_active_day: &'static str,
    pub highest_day: fn(&str, &str) -> String,
    pub per_turn: &'static str,
    pub costed_turns: fn(&str) -> String,
    pub from_cache: &'static str,
    pub from_cache_sub: &'static str,
    /// When cost started being counted.
    pub counted_since: fn(&str) -> String,
    /// No cost in the period.
    pub cost_empty: &'static str,
    /// What the cost is.
    pub cost_note: &'static str,
    /// Under the Overview: how its figures come about.
    pub how_title: &'static str,
    pub how_counted: [&'static str; 3],
    /// Only shown when the period has estimated days.
    pub how_estimated: &'static str,
    /// Table headings.
    pub col_provider: &'static str,
    pub col_model: &'static str,
    pub col_workspace: &'static str,
    /// Part of the total, in percent.
    pub col_share: &'static str,
    pub col_input: &'static str,
    pub col_output: &'static str,
    pub col_cache: &'static str,
    /// Cache reads as part of all input, in percent.
    pub col_of_input: &'static str,
    pub col_tokens: &'static str,
    pub col_prompts: &'static str,
    pub col_cost: &'static str,
    pub col_last_active: &'static str,
    /// A workspace no longer stored.
    pub removed_workspace: &'static str,
    /// Cards of the Activity tab.
    pub streak: &'static str,
    pub longest_streak: fn(i64) -> String,
    pub days: fn(i64) -> String,
    pub busiest_day: &'static str,
    pub peak_hour: &'static str,
    pub peak_hour_sub: &'static str,
    pub tool_calls: &'static str,
    pub per_prompt: fn(&str) -> String,
    pub when_you_work: &'static str,
    /// Tooltip of a calendar or hour cell: when, and how many prompts.
    pub cell_tip: fn(&str, u64) -> String,
}

pub const EN: Strings = Strings {
    title: "Usage",
    heading: "Historical data",
    close: "Close usage",
    loading: "Reading usage…",
    error: |e| format!("Could not read usage: {e}"),
    empty: "No usage yet. It shows here after your first message.",
    tab_overview: "Overview",
    tab_cost: "Cost",
    tab_providers: "Providers",
    tab_workspaces: "Workspaces",
    tab_activity: "Activity",
    week: "7 days",
    month: "30 days",
    quarter: "90 days",
    year: "1 year",
    all_providers: "All providers",
    months: [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ],
    weekdays: ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"],
    date: |month, day| format!("{month} {day}"),
    cost: "Cost, API-equivalent",
    cost_not_a_bill: "An estimate, not a bill",
    not_reported: "Not reported",
    tokens: "Tokens, input + output",
    prompts: "Prompts",
    active_days: "Active days",
    days_of: |active, all| format!("{active} of {all}"),
    vs_previous: |pct| format!("{pct:+}% vs the period before"),
    tokens_per_day: "Tokens per day",
    tokens_per_week: "Tokens per week",
    cost_per_day: "Cost per day",
    cost_per_week: "Cost per week",
    cost_by_provider: "Estimated cost by provider",
    estimated_note: "Includes estimated days",
    estimated: "Estimated from each session's total",
    by_provider: "By provider",
    by_model: "By model",
    cache_by_provider: "Cache by provider",
    by_workspace: "By workspace",
    other: "Other",
    prompts_5_weeks: "Prompts per day, last 5 weeks",
    prompts_26_weeks: "Prompts per day, last 26 weeks",
    per_active_day: "Per day with a cost",
    highest_day: |cost, day| format!("Highest: {cost}, {day}"),
    per_turn: "Per turn",
    costed_turns: |n| format!("Turns with a cost: {n}"),
    from_cache: "Input from cache",
    from_cache_sub: "Cached input is cheaper",
    counted_since: |day| format!("Counted since {day}"),
    cost_empty: "No cost in this period. It is counted from each new turn, for providers that report one.",
    cost_note: "What these turns would cost at API prices, as the provider's CLI reports it. Subscriptions are not billed per token.",
    how_title: "How these numbers are calculated",
    how_counted: [
        "Scope: only sessions created in Xade Code. Imported sessions are left out.",
        "Tokens: input plus output, as each provider's CLI reports them after a turn. Cache reads are shown apart. Shares are of these tokens.",
        "Cost: what the turns would cost at API prices, as the provider's CLI reports it, so it is an estimate and not a bill. Providers that report no cost are left out.",
    ],
    how_estimated: "Older days are estimates: Xade Code kept only each session's total then, so it is spread over the days the session was used. Claude's input is too low on those days.",
    col_provider: "Provider",
    col_model: "Model",
    col_workspace: "Workspace",
    col_share: "Share",
    col_input: "Input",
    col_output: "Output",
    col_cache: "Cache read",
    col_tokens: "Tokens",
    col_of_input: "Of input",
    col_prompts: "Prompts",
    col_cost: "Cost",
    col_last_active: "Last active",
    removed_workspace: "(removed)",
    streak: "Current streak",
    longest_streak: |n| format!("Longest: {}", (EN.days)(n)),
    days: |n| if n == 1 { "1 day".to_string() } else { format!("{n} days") },
    busiest_day: "Busiest day",
    peak_hour: "Peak hour",
    peak_hour_sub: "When you send the most prompts",
    tool_calls: "Tool calls",
    per_prompt: |n| format!("{n} per prompt"),
    when_you_work: "When you work: prompts by weekday and hour",
    cell_tip: |when, n| if n == 1 { format!("{when}: 1 prompt") } else { format!("{when}: {n} prompts") },
};
