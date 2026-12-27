# UI behavior

UI behavior is what each kind of thing on Gluono's page does: the order a
page and a dialog read in, which idiom a control reuses, when a press takes
effect, and how a destructive press is confirmed. What each page and dialog
holds is [window.md](window.md); colours and classes are
[visual.md](visual.md).

## Order

A page and a dialog read top to bottom, the read-only blocks first and the
blocks a person changes after them, never mixed in one block. Each page's and
each dialog's order is said in one paragraph, and a dialog is framed blocks,
one per step of what the dialog is for. The details pages are read only and
have no button.

| Position | What goes there |
| --- | --- |
| First | What is: the facts, the state, the usage |
| After | What a person changes, ending in the one action that commits it |

## One idiom per kind of control

| The person | Control | Where Gluono uses it |
| --- | --- | --- |
| Chooses one of several | the picker | **存储** in **配置 LFS**, the site kind, the storage kind, **语言**, **主题** |
| Gives a run of short values | removable chips, a field and **添加** | **跟踪规则** |
| Reads a fact | the fact row: one fact per row, its name muted at the left, its value in mono at the right | **关于**, the details pages' first cards, the usage figures |
| Turns one setting on or off | the switch: its name and one line, the track at the right | **转换已有文件**, **提交后推送**, **登录时启动**, **路径风格地址** |
| Changes what a chart groups by | the tabs over the chart | **按规则** and **按文件** |
| Types a value | an input across the full width of its row | every field of a dialog |

| Rule | Reason |
| --- | --- |
| A control for one of several is the picker, never the browser's own `<select>` and never a row of chips. Chips are for a run of short values alone. | Each web view draws its own `<select>` in its own style, and a page then shows menus that do not match. |
| A second idiom for a thing that has one is never added. | A plain copy of an existing idiom is learned once. |

## The picker

The picker is a control shaped like an input, its caret at the right, over a
list laid on the window:

- the list is as wide as the control and sits on the window itself, so no
  scrolling box clips it;
- a row is the name at the left and, in the faint text colour at the right,
  the detail that tells two rows apart: a host, a domain, a storage's kind;
- the row under the pointer and the row already chosen lift to the elevated
  surface and take the accent as text;
- a row set apart, as **目录** among the storage kinds, sits under a rule;
- five rows show at once, and the rest scroll;
- Escape closes the list, and so does a press outside it.

A picker that cannot change, as a configured repository's **存储**, is
disabled and shows its value.

## Chips

The tracked patterns are chips, each with × to remove it, then a field and
**添加**. Enter in the field adds as **添加** does. A blank value or a
duplicate is dropped at the add. A chip keeps the order it was added in.

## Details are pages

A repository's and a storage's details are pages, reached from their row's
**详情**, and never dialogs.

| Rule | Reason |
| --- | --- |
| A record with sections of its own is a page, and a dialog is for one interaction that must finish: signing in, configuring LFS, adding a storage, cleaning. | A dialog interrupts the person until they choose, and reading details interrupts nothing. |

## When a press takes effect

| Kind | When it acts |
| --- | --- |
| A dialog's choices | on its committing button: **提交**, **测试并添加**, **移入回收站**, **永久删除**, **初始化**. **取消** drops them. |
| **忘记** | on the second press |
| Fetching what lies outside this machine | on a press on refresh |
| The filter, the chart's tabs, a picker inside a dialog | at once, on the page alone, with nothing sent |

A press asks the service, and its outcome reaches the page in the next state
document ([window.md](window.md), "One state, pushed").

## Destructive presses

**忘记** arms on its first press and acts on its second:

| Press | What the button does |
| --- | --- |
| The first | fills red, its label **再按一次忘记** |
| A second, within 5 s | acts |
| One anywhere else, or none for 5 s | returns to **忘记** |

There is no confirmation dialog for it. A destructive action repeated on
every row arms instead of opening a dialog, because a dialog per row is one
nobody reads by the third time.

**清理** opens a dialog in its place: it lists what moves to the trash, by
repository and by file, with the total, and acts on **移入回收站**. Both the
button that opens it and the button that confirms it are red.

**清空回收站** opens a dialog in the same way: it lists what the trash
holds, by repository and by file, with the total, and deletes it for good on
**永久删除**. A file's row of either dialog is pressed to open and to close
the lines of its versions.

## Keys

A storage's key is typed into a password field once, sent with the add, and
never shown again.

| Rule | Reason |
| --- | --- |
| A key the window is given is write-only: no field is filled from a stored key, and the state document holds none. | A key never enters the state document the page reads, so no field can be filled from one. |

## An interaction no page covers

A control, a state or a gesture that [window.md](window.md) and this page do
not name is not invented in the page. Where an established app already has
the feature, its logic is followed, and the change names the app it
followed. A new interaction is the user's decision, asked before it is built.
