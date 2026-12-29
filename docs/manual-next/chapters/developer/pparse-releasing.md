# Releasing pparse

This chapter is for whoever gives a version of pparse to other people. It has the ten steps from the last change to the published files, and says what to look at before each one can't be undone.

> **The question.** A version is about to leave this computer. What has to be true of it, in which order is it done, and which steps are final?

## One number for two programs

pparse and pparse-view are in one repository, and they're released together: one version, one tag, one list of changes. The version is three numbers, as in `0.3.2`, and each has a job:

| Raise | when | Example |
| --- | --- | --- |
| the last, `patch` | something was repaired, and nothing else changed for whoever uses it | 0.3.2 → 0.3.3 |
| the middle one, `minor` | something new is there, or, before 1.0, something works differently | 0.3.2 → 0.4.0 |
| the first, `major` | something that worked has to be changed by its users | 1.4.0 → 2.0.0 |

This is called **semantic versioning**. pparse-models and yannt rely on it: they accept every pparse with the same middle number, `>=0.1,<0.2`. So a new middle number needs a new version of both.

A parser has a version of its own, which `pparse plugins` prints. It says when the parser answers something else for the same file, and has nothing to do with a release.

## The ten steps

The first eight happen on your computer only, and can be undone. The last two can't.

**1. Start clean.** Be on `main`, with everything committed. `git status` shows nothing that belongs in the release.

**2. Raise the version.** It's written in ten places, among them the lock files of three Rust workspaces. Nobody should have to know them, so there's a command. Look first, then do it:

```text
$ ./do bump-version minor --dry-run
python/pyproject.toml                        0.1.0 -> 0.2.0
python/thirdparty/pparse/__init__.py         0.1.0 -> 0.2.0
rust/pparse-host/Cargo.toml                  0.1.0 -> 0.2.0
...
Nothing was changed.
$ ./do bump-version minor
```

It takes `major`, `minor`, `patch`, or a version, as `0.3.2` or `0 3 2`. If the files disagree, it refuses to count and wants the version itself. The list of files is `tools/versions.txt`.

**3. Write down what changed,** in `CHANGELOG.md`, under a heading with the version: `## 0.2.0`. Write it for people who use pparse. A new format belongs there, and a tidier function doesn't.

**4. Commit both.** This is the commit that will be released.

**5. Test everything.**

```text
$ ./do test-full
$ ./do test-view
```

This takes long, and it's the one time when that's right. Skipped tests are listed as skipped: read which ones, since a missing tool can hide a broken part.

**6. Make the files.**

```text
$ ./do package
```

They're in `dist/`, each with the version in its name:

| File | What's in it |
| --- | --- |
| `pparse-0.2.0-linux-x86_64.tar.gz` | the commands pparse and pparse-view, and every plugin |
| `thirdparty_pparse-0.2.0-py3-none-manylinux….whl` | the Python host, with the plugins in it |
| `pparse-manual-0.2.0.pdf`, `.epub`, `-web.tar.gz` | this manual |

The manual needs docpub. Without it the command says that it skipped it. `./do build-vsix` and `./do build-app` add the extension for VS Code and the native app, with the plugins of pparse alone.

The archive and the wheel bring a file `LICENSES-THIRD-PARTY.txt`, with the licenses of the crates and rules that are in them. It's written by `tools/licenses.py` at each build. Look for the words "brings no text": there, a crate only names its license.

**7. Try what you made, and not what you built.** Your computer has everything already, and proves nothing. Use an empty environment and an empty folder:

```text
$ python3 -m venv /tmp/try
$ /tmp/try/bin/pip install dist/thirdparty_pparse-0.2.0-*.whl
$ env -u PPARSE_PLUGINS /tmp/try/bin/python -m thirdparty.pparse parse FILE
$ tar -xzf dist/pparse-0.2.0-linux-x86_64.tar.gz -C /tmp/try
$ env -u PPARSE_PLUGINS /tmp/try/pparse-0.2.0-linux-x86_64/pparse parse FILE
```

`env -u PPARSE_PLUGINS` takes away what your shell knows about plugins. Without that, you'd test the ones from yesterday's build.

**8. Tag the commit.**

```text
$ git tag -a v0.2.0 -m "pparse 0.2.0"
```

**9. Push,** the branch and then the tag: `git push origin main`, `git push origin v0.2.0`. From here on, others may have it. If something is wrong now, make 0.2.1. Never move a tag that was pushed, as those who have the old one won't be told.

**10. Publish the files** from `dist/`. Nothing here does that for you, and where they go isn't decided yet.

> **Rule.** A version that others can have is never changed. A mistake gets the next number.

## What stands in the way today

Version 0.1.0 has been prepared, and not released. pparse has no license yet, and without one nobody may use what's published. The static programs contain glibc, whose license asks for something in return. The workspace yannt-ws keeps the list of such questions, and its chapter about releasing everything says how the packages follow each other.

## Summary

A release is one commit with a version in ten files, a list of changes, a full test, and files that were tried where nothing else was installed. Until the push everything can be done again. After it, only the next version helps.
