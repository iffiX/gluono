# JavaScript style

Gluono's page code is `gluono/frontend/app.js`: plain JavaScript that
`gluono/frontend/index.html` loads in the window and `demo/index.html` loads over
sample data, with nothing built between the file and the web view. What the
page draws is [window.md](../design/general/window.md); the names follow
[naming.md](naming.md).

## No toolchain

| Rule | Reason |
| --- | --- |
| The page is plain HTML, CSS and JavaScript: no framework, no library, no bundler, no `package.json` and no compile step. | The demo opens from disk with nothing built, and the window loads the same files with no build step between them and the web view. |
| The window and the demo load the same files, and only the bridge differs. `app.js` never asks which of the two it runs in. | The demo is the approved reference, so it runs the code the window runs. |

## Files

| File | Holds |
| --- | --- |
| `gluono/frontend/index.html` | the frame: the head with `#back`, `#page_title` and `#refresh`, then `#content` and `#tabs`, and the `#words` slot the service fills with both catalogs; it loads `style.css`, `bridge.js` and `app.js` |
| `gluono/frontend/bridge.js` | `window.gluono_bridge` over the window program's `window.gluono_host`: `state()`, `ask(action, parameters)`, `pick_folder(start)`, `open_url(url)` |
| `gluono/frontend/style.css` | the two palettes and every rule ([visual.md](../design/general/visual.md)) |
| `gluono/frontend/app.js` | the page's code |
| `gluono/frontend/locales/en.json`, `gluono/frontend/locales/zh-CN.json` | the two catalogs, one per language, under the keys `app.js` uses; the service writes both into the frame's `#words` slot, and `demo/demo_words.js` does in the demo |
| `demo/index.html` | the same frame at the window's opening size, with the `#words` slot; it loads `demo_words.js`, `demo_bridge.js`, then `../gluono/frontend/app.js`, then `demo_scene.js` |
| `demo/demo_words.js` | both catalogs written into the demo's `#words` slot, so the demo opens from disk; a test keeps it equal to `gluono/frontend/locales/` |
| `demo/demo_bridge.js` | `window.gluono_bridge` answered from `DEMO_STATE`, the document's shape, with the four methods of `bridge.js` |
| `demo/demo_scene.js` | the URL parameters that open one page or one dialog for a screenshot |
| `gluono/frontend/tests/` | the page's tests, and `fetch_host.js`, a `window.gluono_host` over `fetch` for a browser test against `gluono --dev serve`, which never ships |

## The order of `app.js`

A reader finds a thing by its place in the file:

1. The words, then the constants: the pages, the site kinds, the storage
   kinds, the themes, the languages, the icons.
1. `view`, what the page holds of its own, then the arming of a destructive
   button, then `state`.
1. The helpers that build an element and use no state: `word`, `size`, `h`,
   `button`, `card`, `row`, `field`, `toggle`, `block`, `dialog`, `picker`,
   `facts`.
1. Each page, in the bar's order, each followed by its details page and its
   dialogs.
1. `draw`, which draws the frame and the open page from `state` and `view`.
1. The start: the first document asked of the bridge and drawn.

A comment over each function says what it draws or returns, as
[comment.md](comment.md) says.

## How state reaches the page

| Rule | Reason |
| --- | --- |
| `state` is the last document the bridge gave, and `draw` draws the whole page from `state` and `view` alone. | The service holds the one state, and a second source on the page drifts from it. |
| `view` holds what is the page's own and nothing else: the open page, the open details, the filter's text, the site kind picked in the add card, each chart's grouping, the armed button and whether the init dialog is open. An open dialog's draft is that dialog's. | These choices change no file and no storage, so the service has nothing to hold for them. |
| The page never changes `state`. A press asks the service, and its outcome arrives as the next document. | A guess on the page outlives the fact it was guessed from. |
| The page keeps no timer but the 5 s of an armed button. | Every other wait is a job, and a job is in the document. |
| The page draws nothing from a `mousedown` to its `click`. A document that arrives in between is drawn after the `click`. | A draw replaces the button under the pointer, and that button never receives its `click`. |
| A string from the document or a catalog enters the page as text, never as markup. Only the constant icons are markup. | A repository's name, a path or a commit message is text from outside the program. |

## Connecting a button

A button keeps its look, its word and its place from the demo; connecting it
changes what its press does and nothing else:

| Rule | Reason |
| --- | --- |
| The handler asks the bridge for one action, with the parameters the action needs, and changes nothing on the page itself. | The answer comes back as the next document. |
| A button that starts a job reads the job from the document, on the thing the job belongs to: while it runs, the button shows a spinner and the in-progress word and is disabled. | A button is its job's indicator ([window.md](../design/general/window.md), "The button rule"). |
| A row's error line is the wording of `code.<code>` for the code the document holds on that row. A dialog shows the code its committing press returned, inside the dialog. | A failure shows where the person pressed. |
| A disabled button and its reason line are computed from the document, the same way on every draw. | The reason and the button cannot disagree. |
| A dialog sends its draft with its committing press and closes when the answer has no code. | **取消** drops the draft, and nothing reached the service before the press. |

## Words

`word(key, params)` returns the key's text in the chosen language, the
English text behind it, and the key itself when neither catalog has it. A
`{name}` in the text is replaced from `params`.

| Rule | Reason |
| --- | --- |
| Every word a person reads comes from a catalog, never from a literal in the code. | A literal has one language. |
| A sentence is one key with named placeholders, never a join of keys and values. | A joined sentence has one language's word order fixed in it. |

How a string is worded is [ui_text.md](../design/general/ui_text.md).

## Naming

| Rule | Reason |
| --- | --- |
| Functions and variables are `snake_case`, constants `UPPER_CASE`, and a boolean starts with `is_` or `has_`: `is_armed`, `is_public`. CSS classes and ids are `snake_case`: `card_header`, `row_actions`. | The page reads as the Rust code does. |
| A field from the document keeps the service's spelling: `is_push_due`, `obsolete_count`. | One field has one name on both sides of the bridge. |
| A function that builds a page ends in `_page`, one that opens a dialog in `_dialog`. | A reader finds a screen's code by its name. |

## Tests

The page's tests are in `gluono/frontend/tests/`, in files that end in `.test.js`,
and run with `node --test 'gluono/frontend/tests/**/*.test.js'`, following
[tests.md](../design/general/tests.md). They fail when:

- the two catalogs differ in their keys;
- a key the code uses is absent from `en.json`;
- a code the service returns has no `code.<code>` key.
