# Adding assets with a language model

A language model never gets access to the library. It is given the catalogue as
text and answers with a **recipe**, which is validated like any other input before
an asset exists. That holds whether the studio asks a connected model itself or you
carry the prompt to a model by hand.

Use this when "Make from words" does not know a word. "Pesumo dengan baju tentara"
is in the word list; "astronot di bulan" is not, and goes through a recipe.

## Two ways to ask

**Connected.** Give the studio a service that speaks the OpenAI chat-completions
protocol (Library > Ask a language model: base URL, API key, model) and it runs the
loop below by itself: `POST /api/v1/llm/recipes` with `{ "brief": "...", "type":
"character" }`. A rejected answer goes back to the model with the fields to fix, up
to three tries. With "ask by itself" on, Make from words does this whenever it
knows no word.

- The key is stored in `llm.json` in the data folder, readable by its owner only.
  It is never returned by the API, never logged and never put in a URL. The
  environment variables `ASSET_STUDIO_LLM_BASE_URL`, `ASSET_STUDIO_LLM_API_KEY` and
  `ASSET_STUDIO_LLM_MODEL` take its place when set.
- The base URL must be `https`, or `http://localhost` for a model on the same machine.
- Only the brief and the catalogue prompt are sent to the service.
- `GET /api/v1/llm/models` lists what the service offers; the UI shows it as a
  searchable dropdown. When a model is out of quota the service's own message is
  shown, so another model can be picked.

**By hand.** Without a connection, or with a model the studio cannot reach, carry
the prompt over and the answer back yourself. This is the loop underneath both ways.

## The loop

1. **Get the prompt.** It lists every id the catalogue has and the recipe format.

   ```bash
   curl -G http://127.0.0.1:4317/api/v1/recipes/prompt --data-urlencode "brief=astronot di bulan" --data-urlencode "type=character"
   ```

   `type` is `character`, or any other asset type (`item`, `environment`, ...) for a
   3D object. In the app: Library > Ask a language model > Copy the prompt.

2. **Let the model answer.** It returns one JSON object: the recipe.

3. **Send the recipe back.**

   ```bash
   curl -X POST http://127.0.0.1:4317/api/v1/recipes -H "content-type: application/json" --data-binary @recipe.json
   ```

   In the app: paste the answer and choose Make from the recipe. Chatter and a code
   fence around the JSON are ignored.

4. **Fix what was rejected.** A recipe with any problem creates nothing. The reply is
   `422` with `error.issues`: each has a `field` (`look.wear.hat`), a `code`
   (`look_part_unknown`) and the offending `detail`. Give that list back to the model
   and send the corrected recipe again.

`GET /api/v1/assets/{id}/recipe` returns an existing asset as a recipe, for asking a
model to change it.

## What a recipe can say

A character is described by a `look`: skin, hair, face (eye, nose and mouth shape,
marks), `build` from -50 to 50, expression, pose, motion, and one catalogue part per
wear slot with optional colours. Everything is an id from the catalogue.

Anything else is described by a `model`: a palette of up to 8 colours and up to 64
pieces (`ball`, `box`, `cylinder`, `cone`, `capsule`, `torus`), each with a `size`,
a centre `at`, a `turn` in degrees and a palette index. One unit is half a
character; the ground is y = 0.

The prompt carries the exact format and a worked example, so it is the reference.
The Rust types are `Recipe` in `crates/domain/src/recipes.rs`, `Look` and `Model` in
`crates/domain/src/manifest.rs`.

## When the catalogue lacks a part

A recipe can only combine what exists. A model is told to pick the nearest parts
and say what is missing in `description`. If the missing thing matters, it has to be
added to the catalogue, which is a code change with two halves:

1. An entry in `crates/domain/catalog/v1.json`: id, slot, names, `shape`, `params`,
   default colours, tags. Add a word to `words` if people should be able to type it.
2. A branch for its `shape` and `params` in `crates/server/ui/js/figure.js`. A part
   with no builder passes validation and draws nothing.

Run `cargo test -p domain`: the catalogue test checks every part, word and starter.

Objects need no code at all: a new bag, boat or flower is a recipe with a `model`.
