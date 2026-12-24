# icons

The source of the icon Gluono ships: a white wolf's face under a branch of
three nodes, on an orange-red ground.
The window program and the packages read it at build time.

## The files

| File | Used for |
| --- | --- |
| `gluono.svg` | A page that draws the icon, at any size. |
| `gluono_1024.png` | The large file. Packaging scales it down to every size from 32 px up. |
| `gluono_16.png` | The 16 px file, used unchanged at that size. |
| `gluono.ico` | The Windows program's icon: 16, 32, 48, 64, 128 and 256 px in one file. |
| `gluono.png` | The window's and the tray's icon, 512 px. The window program embeds it when it is built. |

## Sizes

| Rule | Reason |
| --- | --- |
| A size from 32 px up is scaled from `gluono_1024.png`. | One large file gives every size a package asks for. |
| 16 px is `gluono_16.png`, and nothing is scaled down to it. | Windows draws a title bar and a tray icon at 16 px, and a face scaled to that size is a smudge. |
| `gluono.ico` and `gluono.png` are kept in the repository. | The window program's build reads them before any packaging step runs. |

## Where the icon comes from

The icon is drawn outside this repository. A changed icon is copied here
whole, its five files together.
