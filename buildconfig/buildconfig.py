#!/usr/bin/env python3
"""The build options of pparse: a menu to choose them (Kconfig here), and the build that follows from them.

    buildconfig.py menuconfig          choose in the terminal
    buildconfig.py guiconfig           choose in a window (needs tkinter)
    buildconfig.py defconfig [NAME]    start from presets/NAME.config; without a name, list them
    buildconfig.py show [NAME]         what the build would do; with a name, that of the preset
    buildconfig.py fetch               download what the menu needs, for later without a network
    buildconfig.py build [NAME]        build into outputs/configured; without a .config, a plain `cargo build --release`.
                                       With a name, build that preset, whatever .config says

The choices are in packages/pparse/.config, and only those that differ from the defaults. --config and --out name another file and
another folder, so that several builds can be kept, or made at once. The menu comes from kconfiglib, which is put
into a virtual environment under outputs/ the first time that it is needed; the download is kept in the cache (PPARSE_CACHE). PPARSE_CARGO is the command to use as cargo.

--with DIR adds the plugins, bundles and presets of another package, such as pparse-models, which has these commands in its Justfile.
The .config and outputs/configured are then in its folder.
"""

import argparse
import glob
import os
import platform
import re
import shlex
import shutil
import subprocess
import sys
from collections import namedtuple
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
RUST = os.path.join(ROOT, "rust")
#: The packages with plugins (rust/plugins), bundles (bundles) and presets (buildconfig/presets): this one, and those of --with.
PACKAGES = [ROOT]
CONFIG = os.path.join(ROOT, ".config")
WORK = os.path.join(ROOT, "outputs", "configured")
VENV = os.path.join(ROOT, "outputs", "kconfig-venv")
#: What is downloaded is kept: in the cache of the repository that this package is in (yannt), or else in one of its own.
ABOVE = os.path.join(ROOT, "..", "..")
CACHE = os.environ.get("PPARSE_CACHE") or os.path.join(ABOVE if os.path.exists(os.path.join(ABOVE, "scripts", "cache-env.sh")) else ROOT, "cache")
WHEELS = os.path.join(os.path.abspath(CACHE), "pip_pkgs", "kconfiglib")
CARGO = shlex.split(os.environ.get("PPARSE_CARGO", "cargo"))
WASM_TARGET = "wasm32v1-none"
#: How rustc is told to build plugins without libc: inside the binary, and as libraries (rust/pparse-sdk/src/bare.rs).
BARE_INSIDE = "--cfg pparse_bare"
BARE_BESIDE = BARE_INSIDE + " --cfg pparse_alone -C link-arg=-nostdlib"
REQUIREMENT = "kconfiglib==14.1.0 --hash=sha256:edcd35a20e7e138a9a9e96149027f805f785e818d2eae400b6fa8b0c8845114a\n"
HEADER = "# Build options of pparse: change them with `just menuconfig`. Only what differs from the defaults is here.\n"

#: Plugins for tests, which are no choice.
NOT_OFFERED = {"example", "conformance"}
#: Ids that are also ordinary words in the source of other plugins (a type of value, a kind of node), where they do not mean the plugin.
WORDS = {"bytes", "stream"}

Plugin = namedtuple("Plugin", "id codec title needs bundles cyclic rust")
Bundle = namedtuple("Bundle", "id plugin profiles files folder")
Source = namedtuple("Source", "id crate title schemes platforms")


class Problem(Exception):
    """Something to tell the user without a traceback."""


# ---------- what there is to choose ----------


def read_bundles():
    sys.path.insert(0, os.path.join(ROOT, "python"))
    from thirdparty.pparse import msg

    found = {}
    for folder in filter(os.path.isdir, (os.path.join(p, "bundles") for p in PACKAGES)):
        for name in os.listdir(folder):
            if name.endswith(".pparse-bundle"):
                with open(os.path.join(folder, name), "rb") as f:
                    b = msg.decode_bundle(f.read())
                id = name[: -len(".pparse-bundle")]
                found[id] = Bundle(id, b.plugin, [p.name for p in b.profiles], [f.path for f in b.files], folder)
    return dict(sorted(found.items()))


def plugin_folders():
    """{id: folder of the crate} in all packages."""
    out = {}
    for p in PACKAGES:
        for n in os.listdir(os.path.join(p, "rust", "plugins")):
            folder = os.path.join(p, "rust", "plugins", n)
            if n not in NOT_OFFERED and os.path.exists(os.path.join(folder, "Cargo.toml")):
                if n in out:
                    raise Problem("two plugins are called %s: %s and %s" % (n, out[n], folder))
                out[n] = folder
    return dict(sorted(out.items()))


def read_sources():
    """{id: source} of all in rust/sources, whatever they run on: spec/source.md. Python 3.9 has no reader for TOML, and four lines of it are needed."""
    out = {}
    for manifest in sorted(glob.glob(os.path.join(RUST, "sources", "*", "Cargo.toml"))):
        with open(manifest, encoding="utf-8") as f:
            text = f.read()

        def value(key, text=text):
            found = re.search(r'^%s = "(.*)"$' % key, text, re.M)
            return found[1] if found else ""

        def names(key, text=text.partition("[package.metadata.pparse-source]")[2]):
            found = re.search(r"^%s = \[(.*)\]$" % key, text, re.M)
            return re.findall(r'"([^"]+)"', found[1]) if found else []

        id = os.path.basename(os.path.dirname(manifest))
        if not names("schemes"):
            raise Problem("%s says no schemes for its source" % manifest)
        out[id] = Source(id, value("name"), value("description"), names("schemes"), names("platforms"))
    return out


def offered(sources, system=None):
    """The sources that can be built here."""
    system = system or {"win32": "windows", "darwin": "macos"}.get(sys.platform, "linux")
    return {id: s for id, s in sources.items() if not s.platforms or system in s.platforms}


def words_of(folder):
    """The string literals in the source of a plugin that can name another one: not in comments, tests or `supersedes`."""
    words = set()
    for at, _, names in os.walk(os.path.join(folder, "src")):
        for name in names:
            if not name.endswith(".rs"):
                continue
            with open(os.path.join(at, name), encoding="utf-8") as f:
                text = f.read().split("#[cfg(test)]")[0]
            for line in text.splitlines():
                if not line.lstrip().startswith("//") and "supersedes" not in line:
                    words.update(re.findall(r'"([\w.-]+)"', re.sub(r"\s//.*", "", line)))
    return words


def title_of(text):
    """What the plugin is for, from the first paragraph of the crate's documentation: its first sentence that says so."""
    lines = []
    for line in text.splitlines():
        if not line.startswith("//!") or not line[3:].strip():
            if lines:
                break
            continue
        lines.append(line[3:].strip())
    text = re.sub(r"^The (generic )?\w+ (parser|codec) plugin( \([^)]*\))?(, for | for |[:.,]\s*|$)", "", " ".join(lines))
    text = re.sub(r"^The (parser|codec plugin) for (the )?", "", text)
    text = re.split(r"[.:](?=\s|$)", text)[0].replace("`", "").replace('"', "'").replace("\\", "/")
    if text.startswith(("Format notes", "Params", "It has no", "The schema", "RFC")):
        return ""
    if len(text) > 60:
        text = text[:60].rsplit(" ", 1)[0].rstrip(",;(") + " ..."
    return text


def read_plugins(bundles):
    folders = plugin_folders()
    ids = list(folders)
    profiles = {p: b.id for b in bundles.values() for p in b.profiles}
    words = {id: words_of(folders[id]) for id in ids}
    needs = {id: sorted((words[id] & set(ids)) - WORDS - {id}) for id in ids}

    # Kconfig does not take two options that select each other (an ELF file can hold GPU code, which is in ELF files): the second is
    # then only told.
    cyclic, state = {id: [] for id in ids}, {}

    def visit(id):
        state[id] = "open"
        for other in list(needs[id]):
            if state.get(other) == "open":
                needs[id].remove(other)
                cyclic[id].append(other)
            elif other not in state:
                visit(other)
        state[id] = "done"

    for id in ids:
        if id not in state:
            visit(id)

    found = {}
    for id in ids:
        with open(os.path.join(folders[id], "src", "lib.rs"), encoding="utf-8") as f:
            text = f.read()
        used = sorted({profiles[w] for w in words[id] if w in profiles and w not in ids})
        found[id] = Plugin(id, "Role::Parser" not in text, title_of(text), needs[id], used, cyclic[id], os.path.dirname(os.path.dirname(folders[id])))
    return found


def symbol(kind, id):
    return "%s_%s" % (kind, re.sub(r"\W", "_", id).upper())


def generate(plugins, bundles):
    """The menus of plugins and bundles, in Kconfig."""
    defaults = ["\tdefault y if DEFAULT_BUILTIN", "\tdefault m if DEFAULT_SEPARATE", "\tdefault n"]
    out = []

    def menu(title, chosen):
        out.append('menu "%s"\n' % title)
        for p in chosen:
            prompt = "%-18s %s" % (p.id, p.title) if p.title else p.id
            out.extend(["config " + symbol("PLUGIN", p.id), '\ttristate "%s"' % prompt, *(["\tdepends on HUNT"] if p.id == "hunt" else []), *defaults])
            out.extend("\tselect %s if PLUGIN_DEPS" % symbol("PLUGIN", n) for n in p.needs)
            out.extend("\tselect %s if PLUGIN_DEPS" % symbol("BUNDLE", b) for b in p.bundles)
            out.extend(["\thelp", "\t  The plugin %s: rust/plugins/%s" % (p.id, p.id)])
            if p.needs or p.bundles:
                out.extend(["", "\t  Hands data to: " + ", ".join(p.needs + ["the bundle " + b for b in p.bundles])])
            if p.cyclic:
                out.extend(["", "\t  Can also hand data to %s, which is not added by itself." % ", ".join(p.cyclic)])
            out.append("")
        out.append("endmenu\n")

    menu("Parsers", [p for p in plugins.values() if not p.codec])
    menu("Codecs", [p for p in plugins.values() if p.codec])
    out.append('menu "Bundles: formats that are a schema for flatbuffers or protobuf"\n')
    for b in bundles.values():
        out.extend(["config " + symbol("BUNDLE", b.id), '\ttristate "%s"' % b.id, "\tdepends on " + symbol("PLUGIN", b.plugin), *defaults])
        out.extend(["\thelp", "\t  A schema for the plugin %s, with the profiles %s." % (b.plugin, ", ".join(b.profiles)), ""])
    out.append("endmenu\n")
    return "\n".join(out)


def generate_sources(sources):
    """The menu of sources, in Kconfig. They follow no default of the plugins: a source gets at bytes that the user has not in a file."""
    out = []
    for s in sources.values():
        out.extend(["config " + symbol("SOURCE", s.id), '\ttristate "%s"' % s.title.replace('"', "'"), "\tdefault n", "\thelp"])
        out.extend(["\t  Opens %s:... (rust/sources/%s)." % (":..., ".join(s.schemes), s.id), "", "\t  Cargo feature: source-%s, or sources for a program beside pparse" % s.id, ""])
    return "\n".join(out)


# ---------- the configuration ----------


def fetch(python):
    """Puts the wheel of kconfiglib into the cache, if it is not there."""
    if glob.glob(os.path.join(WHEELS, "*.whl")):
        return
    os.makedirs(WHEELS, exist_ok=True)
    requirements = os.path.join(WHEELS, "requirements.txt")
    with open(requirements, "w") as f:
        f.write(REQUIREMENT)
    if subprocess.run([python, "-m", "pip", "download", "-q", "--no-deps", "--only-binary=:all:", "--require-hashes", "-r", requirements, "-d", WHEELS]).returncode:
        raise Problem("could not download kconfiglib. With a network, try again; or install it yourself (pip install kconfiglib)")


def with_kconfiglib():
    """Imports kconfiglib. If it is not installed, runs this command again in an environment that has it."""
    try:
        import kconfiglib

        return kconfiglib
    except ImportError:
        pass
    python = os.path.join(VENV, "Scripts" if os.name == "nt" else "bin", "python")
    if os.path.realpath(sys.prefix) == os.path.realpath(VENV):
        raise Problem("no kconfiglib in %s: delete that folder and try again" % VENV)
    if not os.path.exists(os.path.join(VENV, "ready")):
        print("Installing kconfiglib into %s (once)" % os.path.relpath(VENV), file=sys.stderr)
        shutil.rmtree(VENV, ignore_errors=True)
        os.makedirs(os.path.dirname(VENV), exist_ok=True)
        if subprocess.run([sys.executable, "-m", "venv", VENV]).returncode:
            raise Problem("could not make a virtual environment in %s" % VENV)
        fetch(python)
        requirements = os.path.join(WHEELS, "requirements.txt")
        if subprocess.run([python, "-m", "pip", "install", "-q", "--no-index", "-f", WHEELS, "--require-hashes", "-r", requirements]).returncode:
            raise Problem("could not install kconfiglib from %s" % WHEELS)
        with open(os.path.join(VENV, "ready"), "w"):
            pass
    sys.stdout.flush()
    sys.exit(subprocess.run([python, os.path.abspath(__file__), *sys.argv[1:]]).returncode)


def load_kconfig(plugins, bundles):
    kconfiglib = with_kconfiglib()
    os.makedirs(WORK, exist_ok=True)
    generated = os.path.join(WORK, "plugins.kconfig")
    with open(generated, "w", encoding="utf-8") as f:
        f.write(generate(plugins, bundles))
    menu = os.path.join(WORK, "sources.kconfig")
    with open(menu, "w", encoding="utf-8") as f:
        f.write(generate_sources(offered(read_sources())))
    linux = sys.platform.startswith("linux")
    os.environ.update(PPARSE_GENERATED=generated, PPARSE_SOURCES=menu, PPARSE_ON_LINUX="y" if linux else "n", KCONFIG_CONFIG=CONFIG)
    os.environ["PPARSE_ON_LINUX_X86_64"] = "y" if linux and platform.machine() in ("x86_64", "AMD64") else "n"
    os.environ.pop("srctree", None)
    os.environ.pop("CONFIG_", None)
    return kconfiglib.Kconfig(os.path.join(HERE, "Kconfig"), warn_to_stderr=False)


def read_config(kconf, path):
    """Loads a configuration. An option that does not exist is an error: it is a typing mistake, or the plugin is gone."""
    del kconf.warnings[:]
    kconf.load_config(path)
    if kconf.missing_syms:
        raise Problem("%s: no such option: %s" % (os.path.relpath(path), ", ".join("CONFIG_" + name for name, _ in kconf.missing_syms)))
    for warning in kconf.warnings:
        print("warning: " + warning, file=sys.stderr)
    for sym in kconf.unique_defined_syms:
        wanted = sym.user_value
        if wanted is not None and not isinstance(wanted, str) and sym.choice is None and sym.tri_value != wanted and sym.nodes[0].prompt:
            print("note: CONFIG_%s is %s, not %s: other options decide it" % (sym.name, sym.str_value, "nmy"[wanted]), file=sys.stderr)


def save_config(kconf):
    """Only what differs from the defaults, so that the rest, and plugins that are new, follow the defaults."""
    kconf.write_min_config(CONFIG, header=HEADER)


def choose(kconf, window):
    if window:
        try:
            import guiconfig as ui
        except ImportError as e:
            raise Problem("no window without tkinter (%s): install python3-tk, or use menuconfig" % e)
        run = ui.menuconfig
    else:
        import menuconfig as ui

        run = ui.menuconfig
    # The file has only what differs from the defaults, so nearly every option would be marked as new.
    marked = ui._node_str
    ui._node_str = lambda node: marked(node).replace(" (NEW)", "")
    before = os.stat(CONFIG).st_mtime_ns if os.path.exists(CONFIG) else None
    try:
        run(kconf)
    except Exception as e:
        if type(e).__name__ != "TclError":
            raise
        raise Problem("no window (%s): use menuconfig" % e)
    if os.path.exists(CONFIG) and os.stat(CONFIG).st_mtime_ns != before:
        again = load_kconfig(*inventory())
        again.load_config(CONFIG)
        save_config(again)
        print("Build it with `just configured`.")


def inventory():
    bundles = read_bundles()
    return read_plugins(bundles), bundles


# ---------- the build ----------

Plan = namedtuple("Plan", "features profile linked embedded separate_native separate_wasm bundles_in bundles_beside missing static bare name sources_in sources_beside catalogs_in catalogs_beside view")


def plan(kconf, plugins, bundles):
    """What the options mean for the build."""

    def on(name):
        return kconf.syms[name].tri_value > 0

    def chosen(kind, all, value):
        return [id for id in all if kconf.syms[symbol(kind, id)].tri_value == value]

    inside, beside = chosen("PLUGIN", plugins, 2), chosen("PLUGIN", plugins, 1)
    if inside and not (on("BUILTIN_NATIVE") or on("BUILTIN_WASM")):
        raise Problem("plugins inside the binary need Linux, or CONFIG_WASM")
    name = kconf.syms["NAME"].str_value or "pparse"
    if not re.fullmatch(r"[\w.-]+", name):
        raise Problem("CONFIG_NAME is the name of a file, not %s" % name)
    linked = inside if on("BUILTIN_NATIVE") else []
    features = [f for f, there in (("wasm-wasmi", on("WASM")), ("plugin-signatures", on("PLUGIN_SIGNATURES")), ("hunt", on("HUNT")), ("catalog", on("HUNT_CATALOG")), ("static-plugins", linked)) if there]
    sources = [(s.id, kconf.syms[symbol("SOURCE", s.id)].tri_value) for s in offered(read_sources()).values()]
    sources_in, sources_beside = [id for id, v in sources if v == 2], [id for id, v in sources if v == 1]
    features += ["sources"] * bool(sources_beside) + ["source-" + id for id in sources_in]
    level = "z" if on("OPTIMIZE_SIZE") else "2" if on("OPTIMIZE_BALANCED") else "3"
    profile = {"CARGO_PROFILE_RELEASE_OPT_LEVEL": level, "CARGO_PROFILE_RELEASE_STRIP": "true" if on("STRIP") else "false"}
    bundles_in, bundles_beside = chosen("BUNDLE", bundles, 2), chosen("BUNDLE", bundles, 1)
    # That of pparse is a feature of the host. Those of other packages go where plugins go.
    catalogs = [f for p in PACKAGES for f in sorted(glob.glob(os.path.join(p, "bundles", "*.pparse-catalog")))] if on("HUNT_CATALOG") else []
    there = set(inside + beside)
    missing = {id: sorted(set(plugins[id].needs + plugins[id].cyclic) - there) for id in sorted(there)}
    for id in there:
        missing[id] += ["the bundle " + b for b in plugins[id].bundles if b not in bundles_in + bundles_beside]
    return Plan(
        features,
        profile,
        linked,
        [] if linked else inside,
        beside if on("SEPARATE_NATIVE") else [],
        beside if on("SEPARATE_WASM") else [],
        bundles_in,
        bundles_beside,
        {id: names for id, names in missing.items() if names},
        on("STATIC"),
        on("BARE_PLUGINS"),
        name,
        sources_in,
        sources_beside,
        catalogs if inside else [],
        catalogs if beside and not inside else [],
        [what for what in ("VIEW", "VIEW_VSIX", "VIEW_APP") if on(what)],
    )


def describe(p):
    def line(title, names):
        if names:
            print("  %-26s %3d  %s" % (title, len(names), " ".join(names)))

    print("  %-26s      %s" % ("features", " ".join(p.features) or "none"))
    print("  %-26s      opt-level %s, strip %s" % ("profile", *p.profile.values()))
    libc = [what for what, there in (("the binary has its own", p.static), ("native plugins need none", p.bare)) if there]
    if libc:
        print("  %-26s      %s" % ("libc", ", ".join(libc)))
    line("plugins inside, native", p.linked)
    line("plugins inside, WASM", p.embedded)
    line("bundles inside", p.bundles_in)
    line("plugins beside, native", p.separate_native)
    line("plugins beside, WASM", p.separate_wasm)
    line("bundles beside", p.bundles_beside)
    line("catalogs inside", [os.path.basename(f) for f in p.catalogs_in])
    line("catalogs beside", [os.path.basename(f) for f in p.catalogs_beside])
    line("sources inside", p.sources_in)
    line("sources beside", p.sources_beside)
    line("pparse-view", [{"VIEW": "program", "VIEW_VSIX": "vsix", "VIEW_APP": "app"}[what] for what in p.view])
    for id, names in p.missing.items():
        print("  note: %s can hand data to %s, which this build does not have" % (id, ", ".join(names)))


def fill(folder, files):
    """Makes a folder hold these files ({name: source}) and nothing else. Files that are the same are not touched, so that cargo does
    not build the host again."""
    os.makedirs(folder, exist_ok=True)
    for name in os.listdir(folder):
        if name not in files:
            os.remove(os.path.join(folder, name))
    for name, source in files.items():
        with open(source, "rb") as f:
            data = f.read()
        target = os.path.join(folder, name)
        if os.path.exists(target):
            with open(target, "rb") as f:
                if f.read() == data:
                    continue
        shutil.copy(source, target)


def crate(id):
    with open(os.path.join(plugin_folders()[id], "Cargo.toml"), encoding="utf-8") as f:
        return re.search(r'^name = "(.*)"', f.read(), re.M)[1]


def link(ids, folder, env, plugins):
    """An object for each plugin, several at once. Each lane has a target folder of its own, since cargo locks it, and a plugin is always
    in the same lane, so that it is only built again when it changed."""
    lanes = max(1, min(8, (os.cpu_count() or 1) // 3))
    everything = list(plugins)

    def lane(n):
        own = {**env, "CARGO_TARGET_DIR": os.path.join(WORK, "lanes", str(n)), "CARGO_BUILD_JOBS": str(max(1, (os.cpu_count() or 1) // lanes))}
        for id in ids:
            if everything.index(id) % lanes == n:
                r = subprocess.run(["sh", os.path.join(HERE, "link-plugin.sh"), folder, id, crate(id)], cwd=plugins[id].rust, env=own, capture_output=True, text=True)
                if r.returncode:
                    raise Problem("could not make an object of the plugin %s:\n%s" % (id, r.stderr))

    with ThreadPoolExecutor(lanes) as pool:
        list(pool.map(lane, range(lanes)))


def build(p, plugins, bundles):
    target = os.path.join(WORK, "target")
    env = {k: v for k, v in os.environ.items() if k not in ("PPARSE_STATIC", "PPARSE_EMBED")}
    given = env.get("RUSTFLAGS", "")
    env.update(p.profile, CARGO_TARGET_DIR=target)

    def run(title, command, cwd=RUST, **more):
        print("== " + title, flush=True)
        if subprocess.run(command, cwd=cwd, env={**env, **more}).returncode:
            raise Problem("failed: " + title)

    def cargo(title, *args, **more):
        run(title, [*CARGO, "build", "--locked", "--release", *args], **more)

    def flags(more):
        return (given + " " + more).strip()

    def cargo_plugins(title, ids, *args, **more):
        """The plugins of each package, which is a workspace of its own."""
        for rust in dict.fromkeys(plugins[id].rust for id in ids):
            some = [id for id in ids if plugins[id].rust == rust]
            cargo("%d plugins %s" % (len(some), title), *args, *(a for id in some for a in ("-p", crate(id))), cwd=rust, **more)

    def built_wasm(ids):
        return {"pparse_plugin_%s.wasm" % id: os.path.join(target, WASM_TARGET, "release", "pparse_plugin_%s.wasm" % id) for id in ids}

    def bundle_files(ids):
        names = [(n, bundles[id].folder) for id in ids for n in (id + ".pparse-bundle", *bundles[id].files)]
        return {n: os.path.join(folder, n) for n, folder in names}

    host = {}
    if p.linked:
        # Several cargos follow, which are offline: have the crates here first.
        for rust in {RUST, *(plugins[id].rust for id in p.linked)}:
            run("crates", [*CARGO, "fetch", "--locked"], cwd=rust)
        fresh, objects = os.path.join(WORK, "linked.new"), os.path.join(WORK, "linked")
        shutil.rmtree(fresh, ignore_errors=True)
        os.makedirs(fresh)
        print("== %d plugins to link in" % len(p.linked), flush=True)
        link(p.linked, fresh, {**env, "RUSTFLAGS": flags(BARE_INSIDE)} if p.bare else env, plugins)
        fill(objects, {id + ".o": os.path.join(fresh, id + ".o") for id in p.linked})
        shutil.rmtree(fresh)
        host["PPARSE_STATIC"] = os.pathsep.join(os.path.join(objects, id + ".o") for id in p.linked)
    wasm = p.embedded + p.separate_wasm
    if wasm:
        cargo_plugins("as WASM", wasm, "--target", WASM_TARGET)
    if p.embedded or p.bundles_in or p.catalogs_in:
        host["PPARSE_EMBED"] = os.path.join(WORK, "embedded")
        fill(host["PPARSE_EMBED"], {**built_wasm(p.embedded), **bundle_files(p.bundles_in), **{os.path.basename(f): f for f in p.catalogs_in}})
    built, args = os.path.join(target, "release"), []
    if p.static:
        # With --target, the flags are not for the programs that run while building. The folder of its own keeps cargo from building all again.
        host["CARGO_TARGET_DIR"] = os.path.join(WORK, "static")
        host["RUSTFLAGS"] = flags("-C target-feature=+crt-static")
        triple = platform.machine() + "-unknown-linux-gnu"
        built, args = os.path.join(host["CARGO_TARGET_DIR"], triple, "release"), ["--target", triple]
    cargo("pparse", "-p", "pparse-host", "--no-default-features", "--features", ",".join(p.features), *args, **host)
    suffix = ".exe" if sys.platform == "win32" else ""
    programs = {}
    for s in (read_sources()[id] for id in p.sources_beside):
        cargo("the source " + s.id, "-p", s.crate, *args, **{k: v for k, v in host.items() if k in ("CARGO_TARGET_DIR", "RUSTFLAGS")})
        # The host finds it by its scheme.
        programs.update({"pparse-source-" + scheme + suffix: os.path.join(built, s.crate + suffix) for scheme in s.schemes})
    libraries = os.path.join(WORK, "bare") if p.bare else target
    if p.separate_native:
        more = {"CARGO_TARGET_DIR": libraries, "RUSTFLAGS": flags(BARE_BESIDE)} if p.bare else {}
        cargo_plugins("as libraries", p.separate_native, **more)

    prefix, suffix = {"win32": ("", ".dll"), "darwin": ("lib", ".dylib")}.get(sys.platform, ("lib", ".so"))
    names = ["%spparse_plugin_%s%s" % (prefix, id, suffix) for id in p.separate_native]
    beside = {**{n: os.path.join(libraries, "release", n) for n in names}, **built_wasm(p.separate_wasm), **bundle_files(p.bundles_beside), **{os.path.basename(f): f for f in p.catalogs_beside}, **programs}
    out = os.path.join(WORK, "out")
    suffix = ".exe" if sys.platform == "win32" else ""
    exe = p.name + suffix
    os.makedirs(out, exist_ok=True)
    fill(os.path.join(out, "plugins"), beside)
    # A new file rather than new contents: the old one may be running.
    shutil.copy(os.path.join(built, "pparse" + suffix), os.path.join(out, exe + ".new"))
    os.replace(os.path.join(out, exe + ".new"), os.path.join(out, exe))

    view = os.path.join(out, "pparse-view" + suffix)
    if p.view:
        folder = os.path.join(HERE, "..", "view")
        run("pparse-view", [*CARGO, "build", "--locked", "--release"], cwd=os.path.join(folder, "rust"), CARGO_TARGET_DIR=os.path.join(WORK, "view"))
        shutil.copy(os.path.join(WORK, "view", "release", "pparse-view" + suffix), view + ".new")
        os.replace(view + ".new", view)
        for what in ("vsix", "app"):
            if "VIEW_" + what.upper() in p.view:
                plain = {k: v for k, v in env.items() if k not in p.profile and k != "CARGO_TARGET_DIR"}
                more = [a for d in PACKAGES[1:] for a in ("--with", d)]
                if subprocess.run(["bash", os.path.join(folder, "build.sh"), what, "--out", out, *more], env=plain).returncode:
                    raise Problem("failed: %s of pparse-view" % what)
    elif os.path.exists(view):
        os.remove(view)

    size = os.path.getsize(os.path.join(out, exe)) / 2**20
    print("\n%s  (%.1f MiB)" % (os.path.join(out, exe), size))
    if beside:
        # Without any inside, it looks beside itself.
        alone = not (p.linked or p.embedded or p.bundles_in or p.catalogs_in)
        print("It finds its plugins, which are beside it." if alone else "Its other plugins are beside it: %s parse FILE --plugins %s" % (p.name, os.path.join(out, "plugins")))


def presets():
    """{name: file}; that of a package given later counts."""
    files = [f for p in PACKAGES for f in sorted(glob.glob(os.path.join(p, "buildconfig", "presets", "*.config")))]
    return dict(sorted({os.path.basename(f)[: -len(".config")]: f for f in files}.items()))


def main():
    p = argparse.ArgumentParser(usage="%(prog)s COMMAND [NAME] [--with DIR] [--config FILE] [--out DIR]", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("command", choices=["menuconfig", "guiconfig", "defconfig", "show", "build", "fetch"])
    p.add_argument("preset", nargs="?", help="for defconfig, show and build")
    p.add_argument("--with", metavar="DIR", dest="packages", action="append", default=[], help="another package with plugins")
    p.add_argument("--config", metavar="FILE", help="instead of .config in the folder of the package")
    p.add_argument("--out", metavar="DIR", help="instead of outputs/configured there")
    args = p.parse_args()
    global CONFIG, WORK
    PACKAGES.extend(os.path.abspath(d) for d in args.packages)
    CONFIG = os.path.abspath(args.config or os.path.join(PACKAGES[-1], ".config"))
    WORK = os.path.abspath(args.out or os.path.join(PACKAGES[-1], "outputs", "configured"))
    if args.preset and args.command not in ("defconfig", "show", "build"):
        p.error("only defconfig, show and build take a name")

    if args.command == "fetch":
        fetch(sys.executable)
        return 0
    if (args.command == "defconfig" or args.preset) and args.preset not in presets():
        for name, file in presets().items():
            with open(file) as f:
                print("%-12s %s" % (name, f.readline().lstrip("# ").rstrip()))
        if args.preset:
            raise Problem("no preset " + args.preset)
        return 0
    if args.command == "build" and not args.preset and not os.path.exists(CONFIG):
        print("No .config: a plain release build. `just menuconfig` chooses what is in it.", flush=True)
        folders = [os.path.join(p, "rust") for p in PACKAGES] + [os.path.join(HERE, "..", "view", "rust")]
        return next((r for f in folders if (r := subprocess.run([*CARGO, "build", "--release"], cwd=f).returncode)), 0)

    plugins, bundles = inventory()
    kconf = load_kconfig(plugins, bundles)
    if args.command in ("menuconfig", "guiconfig"):
        choose(kconf, args.command == "guiconfig")
        return 0
    if args.command == "defconfig":
        read_config(kconf, presets()[args.preset])
        if os.path.exists(CONFIG):
            os.replace(CONFIG, CONFIG + ".old")
            print("The .config that was there is now .config.old.")
        save_config(kconf)
        print("%s is the preset %s. Change it with `just menuconfig`, build it with `just configured`." % (os.path.relpath(CONFIG), args.preset))
        return 0
    if args.preset:
        read_config(kconf, presets()[args.preset])
    elif os.path.exists(CONFIG):
        read_config(kconf, CONFIG)
    else:
        print("No .config: these are the defaults.")
    todo = plan(kconf, plugins, bundles)
    describe(todo)
    if args.command == "build":
        build(todo, plugins, bundles)
    return 0


if __name__ == "__main__":
    sys.dont_write_bytecode = True
    try:
        sys.exit(main())
    except Problem as e:
        sys.exit("error: %s" % e)
