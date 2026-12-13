# Terminal

A terminal window runs your own shell inside Xade Code, tiled beside chats and files.

## Open one

Press Cmd+Shift+T (Ctrl+Shift+T off macOS), or use the top-left menu: Sessions, then New Terminal. The shell starts in the selected workspace, else the focused session's folder, else your home folder.

## Shell

By default Xade Code starts:

- **macOS and Linux:** your `$SHELL` as a login shell, so your profile loads even when Xade Code is opened from the Dock or a launcher.
- **Windows:** PowerShell 7 (`pwsh`), else Windows PowerShell, else `cmd`.

To use another one, set `terminal_shell` in [`settings.json`](settings.md) to a program name or path, such as `"/opt/homebrew/bin/fish"`. `null` is the default. The setting applies to terminals opened afterwards.

The shell sees `TERM=xterm-256color`, `COLORTERM=truecolor` and `TERM_PROGRAM=xade`, and `LANG=en_US.UTF-8` if you had no `LANG`. Colors follow the dark or light theme; 256-color and 24-bit output shows as the program sends it.

## Keys

While the terminal has the keyboard:

- **macOS:** Cmd shortcuts stay with Xade Code (Cmd+W closes the window). Ctrl keys go to the shell. Ctrl+Tab still switches windows.
- **Windows and Linux:** Ctrl+letter goes to the shell, so Ctrl+W, Ctrl+R and Ctrl+K edit the command line. Ctrl+Shift shortcuts, Ctrl+Tab and Ctrl+1…9 stay with Xade Code. Close the window with its × button or by exiting the shell.

## Copy, paste and scroll

- Drag to select. Copy with Cmd+C; paste with Cmd+V.
- Off macOS, Ctrl+C copies when something is selected and interrupts otherwise; Ctrl+V pastes.
- Right-click for Copy, Paste and Clear.
- Scroll the wheel, or drag the bar at the right, to go back through up to 10,000 lines; typing returns to the end. In full-screen programs such as `less` or `vim`, the wheel moves with the arrow keys.

## Search

Press Cmd+F to search the terminal's history and screen, ignoring case; Enter and Shift+Enter step through the matches and Esc closes. Off macOS, Ctrl+F belongs to the shell, so use the top-left menu: View, then Find in Window. A match split over two lines is not found.

## Closing

When the shell exits (`exit` or Ctrl+D), its window closes. If the shell is killed from outside or never starts, the window stays and says why.

Closing a window or quitting Xade Code ends its shell without asking. Terminals are not reopened at the next start.

## Not yet

Programs get no mouse events, Alt is not Meta, and bold text is drawn in the regular weight.
