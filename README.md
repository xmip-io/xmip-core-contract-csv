# xmip-core-contract-csv

The CSV (comma-separated values) content contract, the reference
technology of [xmip-core-contract](https://github.com/xmip-io/xmip-core-contract):
every non-empty record has as many fields as the first, the header. The
records are the Foundation's walk, `message::record`, which the CSV shape
sections by too: RFC 4180 quoting, `""` for a quote, and a quoted field may
carry a line break. It takes no layout: every CSV is held to its own header.

A Stream is validated a record at a time through that walk streamed
(`message::record`'s `read_records`), a piece and the record that straddles
it held at a time, never the whole Stream, so it holds in bounded memory
whatever its length (open problem 50). The first 100 records of another
field count are each an issue with its line; the rest are counted, and one
last issue says how many.

## The declaration

`src/declaration.rs`: `SETTINGS`, none, since every CSV is held to its own
header, and `NAME`, `csv`, the word a Validate step's `format` names it by
([Adding a contract](../doc/adding-a-contract.md#the-declaration)).

## Verification

The included workflow is manual-only and calls the versioned shared workflow at
`xmip-io/.github@v1`.
