# Privacy

Gluono is a program that runs on your own machines. It has no server of its own, and it sends nothing about you to its author.

## What Gluono keeps

| What | Where |
| --- | --- |
| Your sign-ins to GitHub and GitLab, and your storages' keys | `secrets.json` on your machine, readable by your account alone |
| The names and addresses of your sites, storages and repositories | `config.json` on your machine |
| Your large files | the storage you chose |

**Export** makes one text encrypted with a passphrase you choose. It holds your sites and storages with their keys, and it goes where you put it.

## What Gluono contacts

Gluono contacts the sites you signed in to and the storages you added. **Check for updates** asks GitHub for Gluono's latest release when you select it, and sends nothing about you or your machine but Gluono's version. Gluono has no telemetry and no analytics.

## Google user data

A Google Drive storage signs in to your Google account with one permission, `drive.file`. With it Gluono reaches the files and folders that Gluono itself made in your Drive, and no other file.

| Question | Answer |
| --- | --- |
| What Gluono reads | The e-mail address of the account, and the files and folders Gluono made. |
| What Gluono does with it | The e-mail address names the storage in the window and on the command line. The files are your repositories' Git LFS objects, which Gluono uploads, downloads, moves to the storage's trash and deletes as you ask. |
| Where it is stored | The e-mail address is in `config.json` and the sign-in's refresh token is in `secrets.json`, both on your machine. The objects stay in your Drive. |
| Who it is shared with | Nobody. Each request goes from your machine to Google. |

Forgetting the storage in Gluono deletes the sign-in from your machine. Removing Gluono at <https://myaccount.google.com/permissions> ends its access to your account.

Gluono's use of information received from Google APIs adheres to the [Google API Services User Data Policy](https://developers.google.com/terms/api-services-user-data-policy), including the Limited Use requirements.

## Questions

Open an issue at <https://github.com/iffiX/gluono/issues>.
