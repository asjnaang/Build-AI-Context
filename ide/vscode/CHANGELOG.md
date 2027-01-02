# Changelog

## 0.6.1

- More dependency and build folders are left out of an export. `.github`, and `bin` and `env` with source in them, now come in.
- Key files such as `*.pem` and `id_rsa` come in with the other secret files, only when you ask for them.
- The code graph lists names that start with an accented or other non-English letter.
- The package holds the licences of the libraries inside its engine, in `bin/THIRD-PARTY-NOTICES.txt`.

## 0.1.0

- First public Host: catalog, search, file-format filter, composed selection, gzip export, restore, Agent Contract, filetree, and code graph without installing Python.
- **AI Context** is one export-first panel (search → format → Export → files → options → last export). Restricted Mode cannot write files.
- gzip is the default transport and writes `baic_prompt.md`.
- Oversized files stay unchecked until you check them; then they are included in the export.
