# image_metadata

A [DuckDB](https://duckdb.org) extension that reads what picture files say about themselves: size, camera, lens, date,
place, title, keywords, and whether a picture is marked as made or edited with AI.

```sql
INSTALL image_metadata FROM community;
LOAD image_metadata;

SELECT filename, width, height, camera_model, taken_at
FROM read_image_metadata('photos/**/*.jpg');
```

> The first line works from the day DuckDB has taken the extension into its community list. We ask for that on 31 December
> 2026. Until then, [build it](#build-and-test) and load the file with `duckdb -unsigned`.

It reads JPEG, PNG, WebP, HEIC, AVIF and TIFF, and the size of GIF. It never decodes pixels, and it fetches only the
parts of a file that hold the notes. For a 9.2 MB JPEG on a web server that is one request for its size and one for 64 KB. A folder of 2,047
pictures (1.3 GB) takes 0.3 seconds on an M-series MacBook once the files are in the disk cache.

## Functions

| Function | Returns |
|---|---|
| `read_image_metadata(path)` | One row for each file. `path` is a file, a pattern such as `'photos/**/*.jpg'`, or a list of them. Everything DuckDB can open works, so with `httpfs` also `https://` and `s3://`. |
| `image_metadata(data)` | The same columns but `filename` as one `STRUCT`, for pictures that are already in a query as a `BLOB`. `NULL` when the bytes are not a picture in one of these formats. |
| `image_ai_origin(data)` | Only the AI mark of a `BLOB`: `'generated'`, `'edited'` or `NULL`. |

`read_image_metadata` keeps a row for every file it finds. For a file that is not a picture, every column but `filename`
is `NULL`.

## Questions it can answer

Which focal lengths do I really use?

```sql
SELECT round(focal_length) AS mm, count(*) AS photos
FROM read_image_metadata('photos/**/*.jpg')
WHERE focal_length IS NOT NULL
GROUP BY mm ORDER BY photos DESC;
```

Which uploads still tell the world where they were taken?

```sql
SELECT filename, latitude, longitude
FROM read_image_metadata('s3://my-bucket/uploads/*')
WHERE latitude IS NOT NULL;
```

Which pictures in the shop are marked as AI, and by what?

```sql
SELECT ai_origin, ai_evidence, count(*)
FROM read_image_metadata('shop/**/*')
WHERE format IS NOT NULL
GROUP BY ALL;
```

Pictures in a table work the same way:

```sql
SELECT id, image_metadata(photo).width, image_ai_origin(photo) FROM products;
```

## Columns

| Column | Type | From |
|---|---|---|
| `filename` | `VARCHAR` | the path, as DuckDB found it. Only in `read_image_metadata` |
| `format` | `VARCHAR` | the file itself: `jpeg`, `png`, `webp`, `heic`, `avif`, `tiff` or `gif` |
| `width`, `height` | `UINTEGER` | the file itself, before the picture is turned |
| `orientation` | `UINTEGER` | EXIF, then XMP, 1 to 8: how to turn the picture before showing it |
| `taken_at` | `TIMESTAMP` | EXIF, then XMP. The time on the clock of the camera, without a time zone. A date alone becomes midnight |
| `camera_make`, `camera_model`, `lens_model` | `VARCHAR` | EXIF, then XMP |
| `focal_length` | `DOUBLE` | EXIF, in millimetres |
| `f_number` | `DOUBLE` | EXIF |
| `exposure_time` | `DOUBLE` | EXIF, in seconds |
| `iso` | `UINTEGER` | EXIF |
| `latitude`, `longitude` | `DOUBLE` | EXIF, in degrees. South and west are negative |
| `altitude` | `DOUBLE` | EXIF, in metres |
| `software` | `VARCHAR` | EXIF, then XMP, then PNG text |
| `title` | `VARCHAR` | XMP, then PNG text |
| `description`, `creator`, `copyright` | `VARCHAR` | XMP, then EXIF, then PNG text |
| `keywords` | `VARCHAR[]` | XMP |
| `ai_origin` | `VARCHAR` | see below |
| `ai_evidence` | `VARCHAR` | see below |
| `ai_system` | `VARCHAR` | the AI model or program, where the file names one |
| `has_c2pa` | `BOOLEAN` | whether the file carries Content Credentials |

## The AI columns

`ai_origin` is `'generated'` when the file says that AI made the whole picture, and `'edited'` when it says that AI made
parts of it. `ai_evidence` tells you where that is written. When there are several marks, the first in this list counts.

| `ai_evidence` | What was found |
|---|---|
| `c2pa` | A digital source type inside [Content Credentials](https://c2pa.org) |
| `iptc` | The [digital source type](https://cv.iptc.org/newscodes/digitalsourcetype/) of the IPTC standard, in XMP |
| `parameters` | The settings that Stable Diffusion programs and ComfyUI write into their pictures |
| `aigc` | The label of the Chinese standard GB 45438-2025, when it says "1" (certain) |

Two things to know before you build on it:

- A mark is what the writer of the file claims. This extension does not check the signature of Content Credentials, and it
  counts every step they record, also those of a picture that was used in this one.
- `NULL` does not mean that a person made the picture. Many programs write no mark, and most websites remove marks when
  a picture is uploaded.

## Not read

IPTC-IIM records, maker notes, XMP in GIF files, compressed C2PA manifests, and videos.

## Build and test

You need Rust, Python 3 and `make`.

```shell
git clone --recurse-submodules https://github.com/alexadams6ix/duckdb-image-metadata
cd duckdb-image-metadata
make configure
make release
make test_release                      # the tests in test/sql, inside DuckDB
cargo test -p image_metadata_reader    # the reader alone, also with damaged files
```

The pictures in `test/images` hold notes but no pixels. `cargo run -p image_metadata_reader --example
make_test_pictures test/images` writes them.

The reader is a crate of its own, `crates/reader`, without unsafe code and without DuckDB in it.

## Who makes this

[Imagera](https://imagera.ai), an AI image and video studio. Pictures generated there are marked as AI in the file, and
we wanted to count such marks in our own folders with a query. The extension needs no account and sends nothing
anywhere. MIT license.
