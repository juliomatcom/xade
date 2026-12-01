// Copy for the Saved Teams page (site/teams), its links, and the sections on the Shared Memory page and the landing page.

export const heading = "Save a";
export const headingAccent = "team of models";

export const intro =
  "A saved team keeps its members, their thinking levels, an instructions.md you write and its own team memory. Pick the team and the same roster starts in one window and one folder, with the same instructions and memory.";

export const problem: { title: string; body: string } = {
  title: "Rebuilding the same team takes time",
  body: "A Multi-Session is a team of models in one window. Choosing the same models, and explaining the same roles and rules again, costs time in every session. A saved team keeps both, so the next session starts from the team you already built.",
};

export const stepsTitle = "How it works";

export const steps: [title: string, text: string][] = [
  ["Save in three ways", "In the New Multi-Session dialog, choose New (one-off) and type a name in Save as team. From a running or reopened one-off session, use Save team in its header. Or create a team in the Teams dialog."],
  ["Start from a team", "In the New Multi-Session dialog, pick the team in the Team dropdown. Its members fill the rows, and you can still change them before you start. Starting with edits keeps the link but does not change the saved team."],
  ["Handles from the models", "Each member gets a handle from its model and its place in the saved order, such as #opus-1 or #sonnet-1. Instructions can refer to them, for example: #opus-1 leads."],
  ["Instructions you write", "instructions.md is sent once, at the top of each member's first prompt in a new team session. Edits apply to team sessions started later. Running and resumed sessions are never sent anything new, which keeps provider prompt caches intact."],
  ["Team memory of its own", "A team's memory is part of Shared Memory and is shared by that team in every workspace. A model can only propose a change, which you save or forget with a click. Typed /remember -t and /forget -t apply at once."],
  ["Update or copy", "Update team saves this session's members and thinking levels to the team. Copy as new team makes a second team from this session's roster, with the team's instructions and memory, and the session stays linked to the original."],
];

export const example: { title: string; file: string } = {
  title: "instructions.md",
  file: `# Team roles
- **#opus-1** leads: designs the architecture, splits work into phases and reviews every diff.
- **#neon-1** builds: implements each phase cleanly and keeps tests passing.
- **#gpt-sol-1** verifies: writes edge-case tests and checks for regressions.

## Workflow
1. Agree on a short phased plan before editing files.
2. Keep each phase focused on one small, reviewable change.
3. Run \`cargo test --workspace\` and \`cargo clippy -- -D warnings\` before reporting done.

## Rules
> Keep changes small, native and fast. Never leave \`unwrap()\` outside tests.`,
};

export const manageTitle = "Manage a team";

export const manage: [what: string, how: string][] = [
  ["Save", "Choose New in the Teams dialog, type a name and choose Save. A one-off session can be saved from its header."],
  ["Reuse", "Pick the team in the Team dropdown of the New Multi-Session dialog. Its members fill the rows, and you can change them before you start."],
  ["Update", "Update team, in the header menu of a session started from the team, saves this session's members and thinking levels to the team."],
  ["Copy", "Copy in the Teams dialog makes a second team from the selected one. Copy as new team in a session's header menu makes one from that session's roster."],
  ["Delete", "Removes the team, its instructions.md and its team memory. Past chats stay and reopen as one-off sessions."],
];

export const tableTitle = "What a saved team keeps";

export const columns = ["Item", "Saved with the team?", "Notes"];

export const rows: [item: string, saved: string, note: string][] = [
  ["Members and order", "Yes", "Provider and model of each member, in their saved order. A member whose provider or model is not available is kept and marked, and Start stays off until it is replaced."],
  ["Thinking level", "Yes", "Kept for each member. Update team saves the levels this session uses now."],
  ["instructions.md", "Yes", "Written by you and sent once, in a new team session's first prompt. No size cap. No Xade tag or command lets a model change it."],
  ["Team memory", "Yes", "Part of Shared Memory, up to 4 KB, shared by the team in every workspace."],
  ["Auto mode", "No", "Auto grants permission over one repository. New members start with Auto on, and you can change it in the Multi dialog before you start."],
  ["Chats", "No", "Past chats stay in Xade and reopen as one-off sessions."],
];

export const memoryLink: { title: string; body: string; link: string } = {
  title: "Team memory is part of Shared Memory",
  body: "Each saved team has its own memory, kept in the same plain Markdown format as the other memory files. Shared Memory explains the files, the size limits and how changes are saved.",
  link: "See how Shared Memory works",
};

export const docsLink: { label: string; url: string } = {
  label: "Read the Teams guide",
  url: "https://github.com/juliomatcom/xade/blob/main/docs/teams.md",
};

export const questions: [q: string, a: string][] = [
  ["Do saved teams cost extra tokens?", "Instructions and team memory go in front of each member's first prompt in a new team session. Running and resumed sessions get nothing new, so provider prompt caches stay intact. Commands use no tokens."],
  ["What if I edit the instructions while a team is running?", "The edit is saved to instructions.md and applies to team sessions started afterwards. Running and resumed sessions are never sent anything new. If the file changed on disk while the Teams dialog has it open, choose Reload or Overwrite."],
  ["Can a model change the instructions?", "No. Xade has no tag or command that lets a model change instructions.md. A CLI's own file tools could still edit it if you allow that."],
  ["What if a saved team's model is no longer available?", "The member is kept as saved and marked, and Start stays off until you replace it. Nothing is changed for you."],
  ["Does deleting a team delete its chats?", "No. Deleting a team removes the team, its instructions.md and its team memory. Past chats stay and reopen as one-off sessions."],
];

export const fromMemory: { title: string; body: string; link: string } = {
  title: "Teams",
  body: "Each team can keep its own memory, shared in every workspace, alongside its models, thinking levels and instructions.md.",
  link: "Explore Teams",
};

export const callout: { title: string; body: string; link: string } = {
  title: "Save a team, start it again",
  body: "Save a Multi-Session team once, with its models and an instructions.md. Pick it in the New Multi-Session dialog to start the same roster in one window and one folder. Each team can keep its own memory, shared in every workspace.",
  link: "See Saved Teams",
};
