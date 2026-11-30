# Storage fixture of v0.8.0

`media.db` was written on 2026-11-30 by `flagme-host` 0.8.0 (commit `ad65e48`, storage through the `sqlite3` command-line tool) from five synthetic documents (no real photos, no real GPS data): four with every field (metadata, location, country, thumbnails, CLIP tags and 512-D embedding, duplicate, timeline, weather, OCR, one face with embedding and person, privacy) and one with only the file record.

`expected.json` holds what that host read back from it with a fresh `Storage`: `document_ids`, `get_document` per id, `search` for six queries, `find_similar` (limit 10) for the four photos with embeddings, one `document_id_for_sha256` lookup and the embedding of `doc_fixture01`.

`storage_rusqlite_test` (AC-2, PRD `storage-rusqlite`) checks that the `rusqlite` storage reads the same results from a copy of this file. Do not regenerate it with a newer host.
