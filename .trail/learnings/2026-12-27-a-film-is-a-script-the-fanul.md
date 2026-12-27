---
title: A film is a script the model writes and the browser performs live with library figures
author: Fanul
date: 2026-12-27
branch: main
cost: { minutes: 183, tokens: 1017157 }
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
- A long film is written in three kinds of answers, not one: a plan (chapters and the facts each tells), one cast for the whole film, then each chapter's shots against that cast. One answer cannot hold twenty minutes of shots, and a cast fixed up front keeps a guide and the symbols the same from chapter to chapter and stops every chapter inventing its own copy of the same object.
- A film about real things is written from notes, and the model is held to them: the plan may only use facts from the notes, and a chapter may only say its plan's points. The model arranges and stages; it does not supply facts. After writing, every number and name in the captions is checked against the notes by a script, because "held to" in a prompt is a request, not a guarantee.
- Facts that accuse a named person, guess at the reason behind a resignation, or exist in one opinion piece only are left out of the notes before the model sees them. Deciding that is editorial work that has to happen before the prompt, not in it.
- Real, named people are never cast as characters; a caption may name them when the notes do.
- The writing runs as a background job with a status the page polls. It takes minutes, and a request that long is lost to the first proxy, reload or sleep.
- Chapters are written three at a time and a chapter that fails three corrections gets one fresh conversation: a conversation that has gone wrong three times rarely recovers, and losing a whole film to one chapter wastes everything already paid for.
- The player keeps only the current shot's performers in the scene and lets go of the rest past a limit. Holding every performer of 240 shots at once is hundreds of figures and their face textures.

- Answers from the model are asked for as a stream. A plan for twenty minutes took the model three minutes, two of them thinking before the first word, and the gateway cut a plain request at 110 seconds with 504 Gateway Timeout. A stream keeps the connection speaking, so nothing times out while the model thinks.
- A film is reviewed by four things a viewer trips over, each countable per shot: it shows only the presenters and not its subject, nothing moves, it repeats the staging of the shot before, its caption is a piece of a sentence. The same four are rules for new scripts. "Does the picture fit the words" could not be left to an impression; these four caught 68 of 213 shots in the first long film and matched what the storyboard showed.
- Presenters are marked as guides and every shot must show something that is not a guide. One shared cast of eleven objects could not cover eighteen topics, so chapters about disasters and concerts had nothing to show and fell back to a presenter standing in a field. A chapter may therefore bring up to three objects of its own.
- A finished film is put right without touching what it says. Restaging gives the model the chapter's captions and takes back only pictures: the studio writes the captions and seconds back over whatever the model answered. The words were written from notes and checked, and a second pass by a model is exactly where a number would drift.
- Each cast member keeps a note on what it stands for. Without it a restage used the ballot box ("kotak suara") as a loudspeaker on a concert stage: the name alone was read the other way.
- Sentences cut across shots are joined by code, not by a model: the whole line is held over the shots it was spread across. It cost nothing and could not change a word.
- "Use the nearest part" is no longer the rule for what the catalogue lacks. Asked for a kuntilanak and a nenek lampir, four different models all dressed them in the burial shroud, which hides the arms, the legs and the hair: every ghost came out a pocong. The rule now says to keep the character recognisable and to leave a slot empty rather than use a part that turns it into something else.
- A catalogue part can carry a hint that the prompt shows beside its name, for parts whose name does not say what they do. The shroud's says it covers the whole body and is only for a pocong.

## Tried and ruled out
- Building films on the Stage: the Stage is a flat board of sprites on a tick timeline, with no camera framing, no per-shot backdrop and no crowds. A script needs all three, so films got their own shot model and player.
- Sizing the on-screen text from the workspace width: on a phone the screen shrank but the text did not, and one line covered the picture. The text is now sized from the film screen itself.
- Frames a second as the measure of what a film costs: the app's browser pane paces animation frames itself (about 30 a second, far fewer when idle), so the page now also times its own work per frame, which was under 4 ms.
- Centring the on-screen text with left 50% and a shift: the box may then only be half the screen wide, so every line wrapped early and covered the actors.
- A sun, moon and stars high in the sky: the camera never looks more than about nine degrees above the horizon, so they were out of every frame.
- A system-information crate for memory and processor time: one dependency for four numbers, so the readings come from the C library directly.
- Letting each chapter bring its own cast as recipes: the same flag or arrow would be made a dozen times and the cast limit would be passed by chapter four.
- Asking the search results' own summaries for facts and stopping there: they disagreed on numbers (the stock index on one day, match records), so a reader went through the articles and marked what differed, and the differing figures were dropped.
- Counting shots where something moves as the measure of "enough animation": 97 percent of shots already moved. What made the film feel flat was the same presenter standing beside nothing; the fix was subjects on screen and presenters who look at them, not more motion.
- Restaging two chapters at once with a film read once at the start: the second to finish wrote the film back and undid the first. The film is now read again after the model answers and only that chapter's shots are replaced.
- Joining every run of pieces into one line before restaging: a list of five things became one line over five shots and the stager no longer knew which shot was which item. The prompt now says "picture 2 of 5" for a held line.
- Adding a part for one request and testing only that request: the shroud was tried with "pocong" and nothing else. A new part is tried with its neighbours too, the requests it should not win.
- Opening a page only with something already selected while testing: the Film page threw when opened with no film, because the test always opened one first.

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
- The search tool reported events after this model's training cut-off. Nothing here could be checked against memory; the fact sheet says so and names its sources.
- The job list is in memory. A restart forgets a running job, though the model calls it made are still in the telemetry log.

- crates/domain/src/film_plan.rs (plan, cast and chapter prompts and checks, assemble), crates/application/src/long_films.rs (create_long_film_with_model), crates/server/src/jobs.rs, crates/infrastructure/src/llm.rs (the streamed answer), POST /api/v1/llm/films/long, GET /api/v1/jobs/{id}
- crates/server/ui/js/film.js (film.long action, chapters in the bar, on-stage management), docs/rekap-indonesia-2026-fakta.md
- Breathing does not count as movement any more, and a caption needs three words and a capital: scripts that passed before may be sent back now.
- A guide character can end up standing in for a performer on a stage. No real person is drawn, but it is the nearest this gets to showing one.

- crates/domain/src/film.rs (review, mend_captions, the four rules in check), crates/domain/src/film_plan.rs (ChapterBrief.fixed, hold_to, chapter cast), crates/application/src/film_review.rs (review_film, mend_film_captions, restage_chapter)
- crates/server/src/http.rs: GET /api/v1/films/{id}/review, POST /api/v1/films/{id}/mend, POST /api/v1/llm/films/{id}/chapters/{n}/restage
- crates/server/ui/js/film.js (quality, openBoard, FilmPlayer.stills, the presenters' glance), crates/server/ui/js/film-stage.js (arena, stage)
- A part that hides others (arms, hair) changes what a pose or a hair choice can show. The models asked for long white hair and raised arms and got neither.
- A running job captures its model when it starts. Changing the model in the settings does not change a job already under way.

- crates/domain/src/recipes.rs (CHARACTER_RULES, character_ids), crates/domain/src/wardrobe.rs (PartDef.hint), crates/domain/catalog/v1.json (kafan)
