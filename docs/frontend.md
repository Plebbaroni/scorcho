# Frontend design

How Scorcho looks and behaves. Claude reads this before any work in `web/`. Decisions marked **TBD** are Jared's to make; until then, use the default given and don't invent a new direction.

## Feel

- **One-line brief:** a calm, dark studio tool for listening closely. The audio and the comments are the content; chrome stays out of the way. **TBD:** confirm or replace.
- **References:** **TBD.** Put 2–4 screenshots of apps whose feel you like in `docs/ui/references/` and say what to take from each (e.g. "SoundCloud: comment markers on the waveform", "Linear: density and keyboard shortcuts").
- **Desktop only in v1.** Design for 1280–1920 px wide; nothing needs to work below 1024 px.

## Tokens

Defined once in `web/src/styles/tokens.css` as CSS variables, mapped into Tailwind's theme. Components use tokens, never raw hex values or arbitrary Tailwind values.

| Token | Default | Notes |
| --- | --- | --- |
| Theme | Dark only in v1 | **TBD:** add light later? |
| Background / surface / raised | near-black, two steps lighter | |
| Text primary / secondary / muted | three steps of off-white | |
| Accent | **TBD** (one colour) | Used for playhead, active version, primary buttons only |
| Comment markers | accent at reduced opacity; resolved = muted | |
| Font, UI | **TBD** (default: Inter) | |
| Font, numbers and timestamps | **TBD** (default: JetBrains Mono, tabular figures) | Timestamps must not jitter while playing |
| Radius | 6 px controls, 10 px cards | |
| Spacing | 4 px scale | |

## Layout of the main screen (`/t/[trackId]`)

```
+--------------------------------------------------------------+
| project / track title                    upload new version  |
+-----------------------+--------------------------------------+
| version tree          | waveform + comment markers            |
| (git-graph, newest    | transport: play, time, hi-fi toggle   |
|  at top, branch       +--------------------------------------+
|  heads labelled)      | comments for this version, sorted by |
|                       | timestamp; carried-over ones flagged |
+-----------------------+--------------------------------------+
| persistent player bar (keeps playing across pages)          |
+--------------------------------------------------------------+
```

## Components

- Base: shadcn/ui (Radix) for dialogs, menus, forms, toasts. Restyle via tokens; don't fork components.
- Custom: `Waveform` (wavesurfer.js wrapper), `CommentMarker`, `VersionTree` (SVG), `PlayerBar`, `UploadDropzone`.
- Every custom component gets a Storybook-free demo route under `/dev/components` (dev builds only) so its states can be screenshotted.

## Interaction rules

- **Keyboard:** space play/pause, ←/→ seek 5 s, `c` comment at the playhead, `j`/`k` previous/next comment, `[`/`]` previous/next version.
- **Commenting:** pressing `c` or clicking the waveform pauses nothing; the comment box opens pinned to that time.
- **Optimistic UI** for comments and resolves; roll back with a toast on failure.
- **Loading:** skeletons for lists; the waveform draws from peaks immediately, before audio loads.
- **Empty states** explain the next action ("Upload the first bounce").
- **Accessibility:** visible focus rings, all controls reachable by keyboard, contrast AA against the dark background.

## How design work is done

1. Big visual decisions (accent, fonts, main-screen layout) are mocked first, outside the code, then recorded here with the screenshot in `docs/ui/`.
2. UI PRs include before/after screenshots of every changed screen (Playwright `page.screenshot` into the PR description).
3. A change to anything in this file needs Jared's sign-off; propose it in the PR description instead of just doing it.
