# Recording Demo Media

The demo video and screenshots used on the website, README, and docs are recorded from the real Xade Code app running against scripted models (`apps/desktop/tests/demo/`). Never publish captures of a real session.

## Requirements

- `ffmpeg`
- ImageMagick (`magick`)
- `git`
- A GPU or Mesa (software Vulkan/OpenGL)

## Run

```sh
./scripts/record-demo.sh
```

The script runs the ignored `demo` release tests, writes intermediate captures to `target/demo-media`, and encodes the final assets into:

- `site/public/` (`multi-session.mp4`, `multi-session.webm`, `app.webp`, `app-poster.webp`, `app-home.webp`, `app-terminals.webp`, `app-usage.webp`, `multi-session-new.webp`, and the Computer Use clip `computer-use.mp4`, `computer-use.webm`, `computer-use-poster.webp`)
- `docs/images/` (`multi-session.webp`, `multi-session-new.webp`, `multi-session-member.webp`, `multi-session-team.webp`)

The social share image (`site/public/og.png`) is made by hand, not by this script.
