# Visual style

Gluono's page is dense and mostly monochrome, in a dark palette or a light
one, so that the few coloured things mean something. `gluono/frontend/style.css`
draws it in the tokens of "Tokens", one block per palette.

## One meaning per colour

| Colour | Token | Means on Gluono's page |
| --- | --- | --- |
| Accent | `--color-accent` | what the page is for, and what is selected: the open page in the bar, a picker's chosen row, a chip that is on, a switch that is on, the chosen chart tab |
| Green | `--color-ok`, `--color-signal-ok` | healthy: a storage that answers, a repository that uses LFS |
| Amber | `--color-warn`, `--color-signal-warn` | a step in flight, a change not yet committed and a warning line: the wait of a sign-in, a dialog's lit frame, the line of a commit that carries Gluono's identity, the line of a sign-in without the workflow scope |
| Red | `--color-error`, `--color-signal-error` | failed, and the destructive action itself: a storage that does not answer, **清理**, **清空回收站**, **忘记**, **移入回收站**, **永久删除** |
| Blue and orange | `--color-series-1`, `--color-series-2` | in use and obsolete, in a chart and its legend |
| Green and red of a diff | `--color-diff-added`, `--color-diff-removed`, the green and the red of `--color-ok` and `--color-error` | an added line and a removed line of the init dialog's plan, each on a 9% wash of its colour |
| Grey | `--color-text-muted` | a dot with nothing to report: a repository with no LFS, the **添加存储** row |

A button that removes something is outlined in red whatever its word.

## The glow

The glow, `--shadow-commit`, marks the one action a dialog exists to
perform: **提交** in **配置 LFS**, **测试并添加** in **添加存储** and **初始化**
in its dialog, by the class `commit`. Nothing else wears it: switches, pickers and a row's buttons
report or act and are not the point of a dialog.

| Rule | Reason |
| --- | --- |
| The glow is on the committing action alone, and a disabled one loses it. | Spent on every accent control, it leaves nothing for the committing action, and the dialog loses its obvious next step. |
| Each palette draws its own glow: the accent lit on dark, a tinted drop shadow with a top-edge highlight on light. | A halo of a dark accent on light reads as a smudge. |

## Button looks

The four looks of [window.md](window.md), "The button rule", are four
classes:

| Look | Class |
| --- | --- |
| Accent | `button`, with no class |
| Bordered | `button.bordered` |
| Borderless | `button.ghost` |
| Red | `button.danger`, and `button.danger.armed`, filled red, while it waits for its second press |

## Frames

The grounds ramp: `--color-bg` for the window, `--color-surface` for a card
and a dialog, `--color-bg` again for a dialog's blocks and the fields, and
`--color-elevated` for emphasis.

| Rule | Reason |
| --- | --- |
| A dialog that holds a change to commit lights its outer frame amber, `.card.dirty`, and nothing inside it wears that frame. | The frame answers one question: is there something here not yet committed. |
| A block with nothing to act on is drawn at 40% opacity, `.block.greyed`, as a disabled control is. The rows of a site whose sign-in expired are such a block, `.rows.greyed`, with no frame of its own. | Grey is read as "cannot be pressed". |

## Scroll bars

A scroll bar is two lines of one width: a grey one the length of the
scrolling area, and a lighter one that slides on it.

| Rule | Reason |
| --- | --- |
| The track is a 2 px line in `--color-border-strong`, and the thumb a 2 px line in `--color-text-muted`, both centred in a bar 10 px wide. | The web view's own bar is as wide as a button and differs on each system. A thin line is the same on every system, and at 4 px in a brighter grey it was too bright and too thick. The 10 px are what the pointer can grab. |
| The thumb is in `--color-accent` under the pointer and while it is dragged. | The accent marks what is selected ("One meaning per colour"). |
| The bar has no arrows and no corner. | A wheel, a touchpad and a drag move it. |
| The bar is drawn with `::-webkit-scrollbar`. A browser with no such pseudo-element draws its own thin bar in the same two colours. | The window's web views are WebKitGTK, WebView2 and WKWebView ([window_program.md](window_program.md)), and the demo opens in any browser. |

## Text that does not fit

A name, a folder, an address and a pattern come from the person and from a
site, and have any length.

| Rule | Reason |
| --- | --- |
| No box scrolls sideways. The page, a dialog's body and the picker's list scroll down alone. | A window 440 pixels wide is read from top to bottom. A repository's long name once put a sideways bar under the page. |
| A path, an address and a pattern are one line, `.path_line`: the last part, from its last `/`, stays whole, and what is before it is cut with an ellipsis. The whole text is the line's tooltip. A row's mono line, a dialog's subject, a tracked pattern and a chart's label are such lines. | The last part names the folder, the bucket or the file. A long path and a long storage name are cut, never wrapped. |
| A row's state line and a card's account name are one line, cut at the end with an ellipsis, with the whole text as the tooltip. | As the row above: a text is cut, never wrapped. |
| Every ellipsis is drawn in the page's own font, `--font-sans`. Mono text that is cut sits in a span inside its box `.cut`: the box is in the page's font and draws the ellipsis, the span is in mono. | A web view draws the ellipsis in the font of the box that cuts, and a mono font's ellipsis is three wide dots. Two lines of one row then showed two different ellipses. |
| The tail of a `.path_line` sits against the ellipsis of its cut head. Each time the line's size changes, the page measures the room the head leaves after its ellipsis and moves the tail left by it. | A box cuts its text at a whole character. Its ellipsis can end up to one character short of the box's edge, and the tail then started after a gap. |
| Any other text wraps inside its box, and a word with no space breaks at any character: `overflow-wrap: anywhere` on `body`. A reason, an error and a value of the details pages are such text. | A reason and an error are read whole, the details are where a value is read whole, and no box grows wider than its row. |
| A control of one line cuts its text with an ellipsis: the head's title, an entry of the bar, the picker's field and its rows. The picker's field and rows carry the whole name as their tooltip. | A second line would move what is under the control. |
| A row's title is one line. Its name is cut with an ellipsis and carries the whole name as its tooltip, and its badges stay beside it. | A name on two lines puts its badge on a line of its own. |
| The bar's entries share its width equally. | An entry as wide as its name moves the two beside it when the language changes. |
| An export's armored text wraps in its box. | Its lines are 64 characters and wider than the box, and a copy takes the text with its own line ends. |
| A change to the page is measured before it is called done: a name of 60 characters with no space in every field the page shows, at the window's smallest width and at 440 pixels, in both languages. Nothing scrolls sideways, sticks out of its box or is cut with no ellipsis. | The sample data's names are short, and a fault of this kind shows with a long name alone. |

## Tokens

A palette is one block of tokens in `style.css`: `[data-theme="dark"]` and
`[data-theme="light"]`, the same names in the same order. `data-theme` on
`<html>` names the palette the page is drawn in. The theme is **跟随系统**,
**深色** or **浅色**, and **跟随系统** follows the desktop's scheme.

| Rule | Reason |
| --- | --- |
| The two palette blocks list the same tokens in the same order. Every rule draws in a token, a derived colour is a `color-mix` of one, and a colour literal outside the two blocks is a bug. | A diff then shows a token one palette forgot. |
| A token that refers to another is declared on `[data-theme]`, never on `:root`. | A custom property resolves its `var()` where it is declared. |
| A token that colours text reaches 4.5:1 on `--color-surface`. A colour for no text, a dot's or a chart's, is a token of its own and can sit brighter. | That is what sets the light accents one step darker than the dark ones. |

| Token | Is |
| --- | --- |
| `--color-bg`, `--color-surface`, `--color-elevated` | the three grounds |
| `--color-border`, `--color-border-strong` | a frame and a rule; a bordered button's outline |
| `--color-text`, `--color-text-muted`, `--color-text-faint` | text, a label or a state line, a reason line or a detail |
| `--color-accent`, `--color-ok`, `--color-warn`, `--color-error` | the colours of text and outlines |
| `--color-signal-ok`, `--color-signal-warn`, `--color-signal-error` | the dots |
| `--color-series-1`, `--color-series-2` | in use and obsolete |
| `--color-diff-added`, `--color-diff-removed` | an added and a removed line of a plan |
| `--color-overlay`, `--color-shadow` | the veil under a dialog, a drop shadow |
| `--shadow-commit` | the glow |
| `--font-sans` | the page's own face, and the face of every ellipsis |
| `--font-mono` | the mono face, with the Chinese faces after it |

## Classes

| Class | Draws |
| --- | --- |
| `.wrap`, `.head`, `#content`, `#tabs`, `button.tab` | the window: the head, the page, the bar and its entries |
| `.card`, `.card_header`, `.title_sub` | a card, its bold title and the mono subject beside it |
| `.feat`, `.dot`, `.body`, `.title`, `.badge`, `.note`, `.sub`, `.reason`, `.err`, `.row_actions` | a row ([window.md](window.md), "The row") |
| `.reason.warn` | a reason line in amber: the identity line of **配置 LFS**, the workflow line of a site's card |
| `.block.push_only`, `button.switch.push` | the greyed **提交** block whose push switch alone can be pressed |
| `.path_line`, `.path_head`, `.path_tail` | a path, an address or a pattern on one line, its last part whole ("Text that does not fit") |
| `.name`, `.badges` | a row's name, cut with an ellipsis, and the badges beside it |
| `.cut` | a box that cuts mono text with the page's own ellipsis |
| `.rows`, `.rows.greyed` | a site card's rows, and the greyed block of a site whose sign-in expired |
| `.ok`, `.wait`, `.bad`, `.off` | a dot: green, amber, red, grey |
| `.about`, `.about_row`, `.about_key`, `.about_value`, `.section_label` | the fact rows and a group's small label |
| `.figures` | names at the left and numbers in mono at the right, in a dialog |
| `button.version_file`, `.version_lines` | a file's row of the clean and trash dialogs, pressed to open, and the lines of its versions |
| `.block_title.one_line` | a block's title on one line, cut at the end |
| `.overlay`, `.card.modal`, `.card_head`, `.panel_title`, `.modal_body` | a dialog, its grey title and its scrolling body |
| `.block`, `.block_title`, `.block_head`, `.block_switch`, `.block.greyed` | a dialog's block |
| `.form`, `.field`, `.field_switch`, `.hint`, `.form_actions` | a form, a field with its label, and its buttons at the bottom right |
| `button.switch`, `.switch_track`, `.switch_thumb` | a switch |
| `button.picker_field`, `.picker_panel`, `button.picker_row`, `.picker_rule` | the picker |
| `.chips`, `.chip`, `.chip.on`, `.count` | the chips |
| `.seg_line`, `button.seg`, `.legend`, `.swatch`, `.bars`, `.bar_row`, `.bar_track`, `.bar_tip` | a chart, its tabs, its legend and its hover |
| `.code`, `.update_line` | the sign-in code, the update card's state line |
| `.diff`, `.diff_line.added`, `.diff_line.removed` | a place's lines in the init dialog: mono 12 px, its sign in a column of its own, a long line wrapped |

## Text and motion

Mono is for addresses, folders, names, sizes and counts, and prose and
labels are in the system face. A badge says one word and reports a state:
**公开**, **私有**, **S3**, **目录**. Nothing decorative moves, and a page
changes with no transition, because a fade adds time to every press and
tells nothing.
