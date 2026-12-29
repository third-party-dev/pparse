# FORMAT: apk (container)

Status: complete   Updated: 2026-12-29
(complete = entries, signature blocks and certificates are read and compared with apksigner 35.0.2; for the manifest see FORMAT-android-resources.md)
Blocked: none
Producer(s): Android's build tools, bundletool, others        Extensions: `.apk .aab .apks .xapk .apex .aar`        Issue: yannt-lfp3.33

## Sources
| Source | Kind | Covers | Notes |
| --- | --- | --- | --- |
| source.android.com, "APK Signature Scheme v2", "v3" and "v3.1" | official | the APK Signing Block, signers, numbers of algorithms | facts only |
| Output of aapt2 (2.19) and apksigner 35.0.2 | seen | where everything is; names and digests of certificates | `python/tests/test_apk.py` |
| RFC 5280, RFC 2315 | official | X.509 and PKCS #7, as far as they are read | facts only |

## Samples
`fixtures/android/*.apk`, made by `fixtures/generators/android.py`; nobody has a key for them. The tests make others with aapt2 and apksigner where these are installed.

## Identification
A ZIP (`PK\x03\x04`) whose directory has these names, in this order of preference:

| Layout | Names |
| --- | --- |
| `apex` | `apex_manifest.pb` or `.json`, and `apex_payload.img` |
| `aab` | `BundleConfig.pb` and `base/manifest/AndroidManifest.xml` |
| `apks` | `toc.pb` and a member `*.apk` |
| `xapk` | `manifest.json` and a member `*.apk`, without a manifest of Android |
| `aar` | `AndroidManifest.xml` and `classes.jar`, but no code and no table of resources |
| `apk` | `AndroidManifest.xml` |

Of a directory over 64 KiB, the probe reads that much from both ends. If neither has the names, the extension decides. Alpine Linux calls its packages `.apk`, too: these are gzip and tar, and have no `PK`.

## Structures
Between the last entry and the directory there can be the **APK Signing Block**, which no reader of ZIP sees:
`uint64 size`, pairs, `uint64 size`, `APK Sig Block 42`. The size doesn't count its first field. A pair is `uint64 length, uint32 id, value`.

| Id | Name here |
| --- | --- |
| `7109871a`, `f05368c0`, `1b93ad61` | `v2`, `v3`, `v3.1`: signers |
| `42726577` | `padding` |
| `2b09189e`, `6dff800d` | `source-stamp-v1`, `source-stamp` |
| `504b4453` | `dependencies`, encrypted for Google Play |
| `2146444e` | `play` |
| `71777777` | `walle-channel` |

A signer has signed data (digests, certificates, attributes), signatures and a key, each with its length in front. Versions 3 and 3.1 have the lowest and highest version of Android, too.
Version 1 is that of JAR files: `META-INF/NAME.SF` and a PKCS #7 file, `.RSA`, `.DSA` or `.EC`. Version 4 is a file beside the package, `.idsig`, and is not read.

## How Android reads entries
It doesn't look at the flag for encryption, and takes every method but deflate as "stored", with the unpacked size. Some hostile packages use that to stop other tools. The parser does the same, and `irregular` names what is odd.

## Not done
No signature and no digest is verified. The `.idsig` file is not read. A package whose manifest isn't in the part of a long directory that the probe reads is a plain ZIP if its name says nothing.
