---
title: A film is a script the model writes and the browser performs live with library figures
author: Fanul
date: 2026-12-27
branch: main
cost: { minutes: 1, tokens: 5496 }
id: l-f9dc6b8f
scope: repo
status: active
src: agent
touches:
  - crates/domain/src/manifest.rs
  - crates/server/src/http.rs
  - crates/server/src/ui.rs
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

## Tried and ruled out
- Building films on the Stage: the Stage is a flat board of sprites on a tick timeline, with no camera framing, no per-shot backdrop and no crowds. A script needs all three, so films got their own shot model and player.
- Sizing the on-screen text from the workspace width: on a phone the screen shrank but the text did not, and one line covered the picture. The text is now sized from the film screen itself.

## Watch out
- A film asked from a real model takes about a minute, far longer than one character. The page says so while it waits; do not shorten the HTTP timeout below that.
- A new file under the UI folder must also be added to the embedded file list, or it works with the UI folder override and is missing from the built binary.

In the code:
- crates/domain/src/film.rs (rules, script check, prompt), crates/domain/src/manifest.rs (Film, Shot, Cue), crates/application/src/films.rs (create_film, create_film_with_model)
- crates/server/src/http.rs: POST /api/v1/films, GET /api/v1/films/prompt, POST /api/v1/llm/films
- crates/server/ui/js/film.js (FilmPlayer and the Film page), crates/server/src/ui.rs (embedded file list)
