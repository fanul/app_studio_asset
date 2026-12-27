---
title: A film is a script the model writes and the browser performs live with library figures
author: Fanul
date: 2026-12-27
branch: main
cost: { minutes: 47, tokens: 423301 }
id: l-f9dc6b8f
scope: repo
status: active
src: agent
touches:
  - crates/domain/src/manifest.rs
  - crates/server/src/http.rs
  - crates/server/src/ui.rs
  - README.md
  - crates/application/src/films.rs
  - crates/application/src/lib.rs
  - crates/domain/src/film.rs
  - crates/domain/src/lib.rs
  - crates/domain/src/recipes.rs
  - crates/domain/src/relations.rs
---

## Decided
- A film is stored as an ordinary asset (type animation) whose `film` field holds the cast and the timed shots. That way it gets versions, validation, the audit trail and deletion for free, and its cast shows up as "features" relations, so deleting a cast member is caught by the same dependency check as everything else.
- Nothing is rendered to video. The browser performs the shots live with the same 3D figures the editor draws, because the user asked for "HTML only, just press play" and a render step would add minutes and a dependency for no gain while the film is silent.
- Cast the library lacks is written by the model as recipes inside the same answer, and saved together with the film in one commit. A half-saved film with missing actors can then never exist.
- The reading-time rule lives in the film rules, not in the player: on-screen text may hold about 3 words per second of its shot. A script that breaks it is sent back to the model with the reason, so the viewer never gets a line they cannot finish reading.
- The screenwriting method in the prompt (hook in the first seconds, one idea, beats chained by "therefore", ending decided first, shot times that add up) was distilled from public screenwriting guides found on GitHub; it is our own wording, not copied text.
- In a film an object is placed by the middle of its base, wherever its own pieces were drawn. Models written by a language model are often built off-centre (a cloud two units up), and without this the script's positions and what is seen disagree.
- The page keeps one player and one WebGL canvas for its whole life and only reloads the film into it. Browsers cap the number of WebGL contexts, and the editor and thumbnails already hold two.
- Rule details stay in English because the model reads them in the correction round. The page shows its own localized sentence and takes only the numbers from the detail.
- Every cast member of a film carries a real size (a character's height, an object's longest side) and the player rescales the asset to it. Objects a language model writes come at any size, and scripts were using the cue's scale to size things, which is how a water drop ended up larger than its cloud. A script without sizes is sent back; scale is left for appearing and growing only.
- A shot in which nothing moves is sent back too. "Lively" could not be left to the writer's taste.
- Set dressing (trees, graves, moon, mist) is built by the player from a fixed list the script chooses from, not written by the model: it looks right every time and costs no tokens. It is chosen per shot, never added automatically by the backdrop, because a story may say something is not there yet (no clouds before the cloud forms, and a cast sun plus an automatic one is two suns).
- Everything the stage does by itself (waves, wind, clouds, fireflies, camera swing) is a function of the film time alone, so a frame is the same when played, sought or encoded.
- The telemetry log is written by the server layer, not through a port: use cases return what a job cost, and the model gateway logs each call itself because only it sees the status, the timing and the token counts, also when the call fails.
- The size of a rendered film is measured, not estimated: the page draws every frame and runs it through the browser's encoder at constant quality, counting bytes and keeping nothing.

## Tried and ruled out
- Building films on the Stage: the Stage is a flat board of sprites on a tick timeline, with no camera framing, no per-shot backdrop and no crowds. A script needs all three, so films got their own shot model and player.
- Sizing the on-screen text from the workspace width: on a phone the screen shrank but the text did not, and one line covered the picture. The text is now sized from the film screen itself.
- Frames a second as the measure of what a film costs: the app's browser pane paces animation frames itself (about 30 a second, far fewer when idle), so the page now also times its own work per frame, which was under 4 ms.
- Centring the on-screen text with left 50% and a shift: the box may then only be half the screen wide, so every line wrapped early and covered the actors.
- A sun, moon and stars high in the sky: the camera never looks more than about nine degrees above the horizon, so they were out of every frame.
- A system-information crate for memory and processor time: one dependency for four numbers, so the readings come from the C library directly.

## Watch out
- A film asked from a real model takes about a minute, far longer than one character. The page says so while it waits; do not shorten the HTTP timeout below that.
- A new file under the UI folder must also be added to the embedded file list, or it works with the UI folder override and is missing from the built binary.

In the code:
- crates/domain/src/film.rs (rules, script check, prompt), crates/domain/src/manifest.rs (Film, Shot, Cue), crates/application/src/films.rs (create_film, create_film_with_model)
- crates/server/src/http.rs: POST /api/v1/films, GET /api/v1/films/prompt, POST /api/v1/llm/films
- crates/server/ui/js/film.js (FilmPlayer and the Film page), crates/server/src/ui.rs (embedded file list)
- Timers are slowed to once a second in a hidden tab; the encoder loop yields through a message channel instead.
- A starter the screenwriter should understand needs a note (the Pocong already has its ties); without it the model adds the same thing again as a separate object.

- crates/domain/src/film.rs (sizes, stillness, scenery, effects, stats, render budgets), crates/domain/src/manifest.rs (CastMember.size, Cue.start/end, Shot.scenery/effect/transition)
- crates/infrastructure/src/telemetry.rs, crates/infrastructure/src/llm.rs (llm.call), crates/server/src/http.rs (/api/v1/telemetry, film.create)
- crates/server/ui/js/film-stage.js (FilmWorld), crates/server/ui/js/film.js (FilmPlayer, measureRender), crates/server/ui/js/figure.js (buildShroud)
