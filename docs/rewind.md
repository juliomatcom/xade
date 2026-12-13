# Rewind

Rewind takes a single chat back to one of your messages. The message and everything after it are erased, and the files those turns changed go back to how they were before it. The model then continues from that point, with no memory of what was erased.

## Use it

- Click **[ rewind ]**, shown next to the time of one of your messages. A confirmation dialog lists what will happen; click **Rewind** to go ahead.
- The button appears only when the session is idle and Xade Code has a saved record of the files that message and the later ones changed. Records survive closing the chat and restarting Xade Code.
- Rewind works in single sessions started in Xade Code, in a folder that is a git repository. It is not offered in a Multi-Session, in a session imported from Claude Code or Codex history, or while a turn is running.
- A message whose turns changed no files can be rewound too; then only the history is erased.

## What changes

- **Files.** Only the files those turns changed are touched. A file the turns edited goes back to its earlier text, a file they created is removed, and a file they deleted is brought back. Every other file in the folder, including uncommitted work of your own, is left alone.
- **Chat.** The erased messages disappear from the window and from Xade Code's database, so they no longer show in search.
- **Model.** The provider's own transcript of the session is deleted too, so your next message starts a fresh provider conversation from the history that remains, not from the erased turns. Rewind never changes git history, branches or the index.

A change you made to a file before the model edited it is part of the starting point: rewind returns the file to your version and does not flag it.

Files are restored first, then the chat is erased. If a file cannot be restored, the chat is kept and Xade Code says which files were restored; rewinding again lists them as changed.

## What Xade Code keeps

- For each session Xade Code saves, in its data folder under `rewind/<session id>/`, a log of the turns (file names and content hashes) and a copy of each text file a turn changed, up to 512 KB. Identical copies are stored once.
- Only files git lists as changed are copied. Files git ignores, such as `.env`, never are. Copies of tracked files are kept as they were, so a tracked secret is copied too. The folders are readable only by your user on macOS and Linux.
- Deleting a session deletes its copies, and a rewind removes the copies only the erased turns used. Folders left by sessions that no longer exist are removed when Xade Code starts.

## What the dialog warns about

- **Edited by something else.** If a file was changed after those turns by you, an editor or another program, the dialog lists it and says it will be overwritten. If more such files appear while the dialog is open, it asks again before restoring anything.
- **Cannot be put back.** Binary files, unreadable files and files over 512 KB are not kept, so they are listed and left as they are. A binary file that was already modified before a turn is not tracked at all, so it is not listed.

## Limits in this version

- Only messages sent with a version of Xade Code that saves checkpoints can be rewound; earlier ones have no **[ rewind ]** button.
- A turn whose changes could not be recorded (a folder that is not a git repository, a snapshot that took too long, or a turn Xade Code did not start) stops the messages before it from being rewound.
- Files are compared as text with git's help, so a repository without git, or one git cannot read, has no rewind.
