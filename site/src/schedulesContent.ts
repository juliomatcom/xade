// Structure and non-prose data for the Scheduled Tasks page (site/schedules). Its copy lives under `schedules.*` in en.json.

// Ids of the entries whose text is `schedules.how.steps.<id>`.
export const steps = ["create", "cadence", "quiet", "unattended", "home", "backup"] as const;

// What happens when a run is due; the cells are `schedules.table.rows.<id>.<column>`.
export const rows = ["ontime", "late", "missed", "overlap", "manual", "closing"] as const;

export const limits = ["open", "interval", "auto", "local", "storage"] as const;

export const questions = ["closed", "cron", "window", "approval", "continue", "backup"] as const;

export const docsUrl = "https://github.com/juliomatcom/xade-code/blob/main/docs/schedules.md";
