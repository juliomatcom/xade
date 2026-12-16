# Scheduled Tasks

A scheduled task runs a prompt for you at a time you choose, with the provider and model you pick, in a folder you pick. Nobody has to be at the keyboard: the run happens in the background and its result waits on Home as an ordinary chat.

## Create a task

Open the top-left menu and click **Schedules**, then **New schedule**. Fill in:

- **Title** and **Enabled**. A task that is off keeps its settings and does not run.
- **Workspace**: the folder the run works in.
- **Agent**: provider, model and thinking effort, as in any new session. **Auto** starts **ON**, so the run does not stop to ask for approvals; turn it off to be asked instead (see [Limits](#limits)).
- **Schedule (local time)**, one of:
  - **Once**: a date (`YYYY-MM-DD`) and a time (`HH:MM`). It defaults to the next full hour.
  - **Every**: a number of minutes, at least 5.
  - **Daily**: a time of day.
  - **Weekly**: the weekdays you tick and a time of day.
- **Prompt**: what the agent should do each time.

The dialog shows the next run under the schedule, or the reason a task cannot be saved yet. Click **Save**. **Delete** removes a saved task; a run that is already going finishes. Closing the dialog, switching task or starting a new one with unsaved changes asks first: **Discard** or **Keep editing**.

**Run now** starts a saved task at once, without waiting for its time. It is off while the task is unsaved or its last run is still going.

## What a run does

- It opens no window and takes no focus, so it never interrupts what you are doing. The session starts in the background and ends when the run is done, unless you open it.
- The prompt is sent with a short note in front: no user is present, so do not ask questions, make reasonable assumptions and finish the task. The agent must end its last message with a status tag (`success`, `blocked` or `failure`). Xade Code reads that tag and hides it from the chat.
- A **Once** task turns itself off after it runs. A run that ends without a tag counts as **Success** when the turn ended normally and **Failed** when it errored.
- Each task keeps its last run: the time, the outcome, any error, and **Open session →** to its chat.

## On Home

A scheduled run appears on Home like any session, with a clock icon and a badge: **Running**, **Success**, **Blocked** or **Failed**. Open the card to read the report. From there it is a normal chat: send a follow-up message, and it continues like any other session.

## Missed and overlapping runs

Schedules run inside Xade Code. They do not use cron, launchd or systemd, so they run only while Xade Code is open and your computer is turned on.

- A run that is overdue by up to 2 minutes still fires (for example, after the computer wakes).
- A run that is more than 2 minutes late is not replayed. It is recorded as **Failed** ("Missed (PC off)"), and a **Once** task is turned off. Repeating tasks wait for their next time; no backlog builds up.
- If the previous run of a task is still going when the next is due, the new run is skipped.

## Limits

- Times are your computer's local time. A time skipped by a clock change moves an hour later.
- With **Auto** off, a run that needs approval waits until you open its session and answer.
- A run still going when Xade Code closes is recorded as **Failed** ("The app closed before the run finished").

## Where it is stored

Tasks are saved in `schedules.json` in Xade Code's data folder. They are included in **Export Backup** and **Import Backup**; importing merges tasks by id, and an imported task is active at once.
