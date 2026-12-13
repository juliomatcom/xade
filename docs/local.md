# Zero-Config Local AI

Local AI runs coding agents on your own computer, from models downloaded to your disk. No API key, no terminal, no JSON.

## What it is

- Local sessions run on your machine: a coding agent (OpenCode) talks to an open-weight model that runs on your CPU or GPU.
- Nothing needs an account or a key. Xade Code installs everything the agent needs.
- Local sessions use the same chat, tools, permission prompts and diff review as OpenCode sessions.

## One-click setup

1. Open **Local models…** from the app menu (or the Local row in Status or the setup guide).
2. Pick a model marked **Compatible** for your machine.
3. Click **Install**.

Xade Code installs OpenCode and llama-server itself, verifying each download's SHA-256 checksum, then downloads the model. Each step is shown in the screen, and **Cancel** stops it at any point. Installs run one at a time.

## Choosing a model

The screen reads your hardware and marks each model:

- **Compatible**: runs fully in GPU or unified memory, at full speed.
- **Slower**: runs with partial offload or on the CPU. Works, but slower.
- **Too large**: needs more memory than your machine has. Hidden by default; show it with the toggle to see it dimmed.

On Apple Silicon, the GPU can use about 70% of your RAM. A 48 GB Mac has about 34 GB usable for models. The screen picks the best quantization that fits.

The list is a curated set of open-weight coding models (Qwen, GLM and more).

## Installing any Hugging Face GGUF

- In the **Any HuggingFace GGUF** section of the screen, paste `owner/repo` or a `huggingface.co` URL and click **Fetch**.
- Non-model files (projector, LoRA, draft and imatrix files) are filtered out.
- Split files (`-00001-of-0000N`) are grouped into one model and downloaded together.
- For gated repos, set `HF_TOKEN` in your environment before starting Xade Code. It is sent only to Hugging Face and never stored or shown.

## Using it

- Click **New chat** in the screen, or choose **Local** in the Home picker.
- The model picker in a Local session switches models and offers **Manage local models…**.
- Auto mode and diff review work as they do with OpenCode. With Auto off, Xade Code asks before commands and file changes.
- One model runs at a time. Sessions on the same model share it.
- Local sessions leave out OpenCode's subagent, web, skill and automation tools so each message is read faster. Change that with `local_ai.disabled_tools` in [Settings](settings.md#local-ai-prompt-size).
- The first message waits while the model loads, which can take tens of seconds.
- The model stays loaded for about a minute after the last Local chat closes, so quick follow-ups do not reload it.
- [Computer Use](computer-use.md) works in single Local sessions. The model reads each window as a text list of its elements, so leave screenshots off. How well it does depends on the model.

## Using it with Teams and cloud providers

- Mix Local with Claude, Codex, OpenCode and the other providers in one [Multi-Session](multi-session.md) window or [Team](teams.md).
- Only one local model runs at a time. Give team members that use Local the same local model, or mix Local members with cloud ones.

## Where files live and cleanup

- Everything is under `local/` in your Xade Code data folder (or in `XADE_DATA_DIR` if you set it). Models are in `local/models/`, and the managed agent and runtime are in `local/opencode/` and `local/runtime/`.
- To delete a model, use **Delete** in the screen.
- To remove everything, delete the `local/` folder. Local chats are kept in OpenCode's history; deleting a Local session in Xade Code also deletes it there.

## Privacy

- Models and agents run on your machine. Prompts and code are not sent to a Xade Code server or to a model provider.
- The only network use is downloading the agent and runtime from GitHub and models from Hugging Face.

## Known limitations

- If your OpenCode config sets `enabled_providers` without `local`, or `disabled_providers` including `local`, Local sessions fail. Remove that restriction for Local to work.
- Supported platforms: macOS on Apple Silicon; Linux on x86_64 and arm64; Windows on x86_64. Other platforms do not offer Local AI.
- One model at a time: a second model can run only after the first one unloads.
