# icons

The source of the icon Gluono ships: a white wolf's face with a V of three
joined circles on its forehead, on a round orange-red ground.
The window program and the packages read it at build time.

## The files

| File | Used for |
| --- | --- |
| `gluono.svg` | A page that draws the icon, at any size. |
| `gluono_1024.png` | The large file, transparent outside the round ground. Packaging scales it down to every size from 32 px up. |
| `gluono_16.png` | The 16 px file, used unchanged at that size. |
| `gluono.ico` | The Windows program's icon: 16, 32, 48, 64, 128 and 256 px in one file. |
| `gluono.png` | The window's and the tray's icon, 512 px. The window program embeds it when it is built. |

## Sizes

| Rule | Reason |
| --- | --- |
| A size from 32 px up is scaled from `gluono_1024.png`. | One large file gives every size a package asks for. |
| 16 px is `gluono_16.png`, and packaging scales nothing down to it. | Windows draws a title bar and a tray icon at 16 px. A file drawn for that size replaces this one alone. Version 1.0 has none, and its 16 px file is the large one scaled down. |
| `gluono.ico` and `gluono.png` are kept in the repository. | The window program's build reads them before any packaging step runs. |

## Where the icon comes from

The icon is drawn outside this repository. A changed icon is copied here
whole, its five files together. The files here are version 1.0 of the icon.
