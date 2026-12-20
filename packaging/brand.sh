# The project's user-facing name, sourced by the packaging scripts (the game's window title is
# crates/open-unleashed/src/brand.rs). A working name: change both together. It names no trademark of the
# original game's owners; the READMEs say which game it runs.
APP_ID=OpenUnleashed
APP_TITLE=OpenUnleashed
BUNDLE_ID=dev.openunleashed.OpenUnleashed
# @TITLE@ in a README template -> the title
brand_readme() { sed "s/@TITLE@/$APP_TITLE/g; s/@APP@/$APP_ID/g" "$1"; }
# no_home_inside <file>...: a binary built outside a container must not carry the builder's home directory (paths of sources and
# objects in panic messages, symbol tables or debug info): stop the build when one does
no_home_inside() {
  for f in "$@"; do
    if LC_ALL=C grep -qaF -- "$HOME" "$f"; then echo "$f carries the path of the home directory" >&2; return 1; fi
  done
}
