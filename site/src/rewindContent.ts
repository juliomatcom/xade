// Structure and non-prose data for the Rewind page (site/rewind). Its copy lives under `rewind.*` in en.json.

// Ids of the entries whose text is `rewind.how.steps.<id>`.
export const steps = ["button", "files", "chat", "model", "order", "warn"] as const;

// What a rewound turn did to a file; the cells are `rewind.table.rows.<id>.<column>`.
export const rows = ["edited", "created", "deleted", "yours", "binary", "external"] as const;

export const limits = ["memory", "single", "git", "text", "gap"] as const;

export const questions = ["git", "dirty", "restart", "stored", "multi", "model"] as const;

export const docsUrl = "https://github.com/juliomatcom/xade-code/blob/main/docs/rewind.md";
