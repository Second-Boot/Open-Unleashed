#!/bin/sh
# Writes every texture of your game copy as a PNG, named as the HD texture pack names it, into the exported_textures
# folder here, for your own upscaler. Upscale them 4x, keep the folders and the file names (and the alpha channel),
# and put the result in hd_textures/x4 beside the game. More: docs/en/enhanced.md, HD textures.
DIR=$(cd "$(dirname "$0")" && pwd)
for APP in "$DIR"/*.app; do break; done
exec "$APP/Contents/MacOS/@APP@" --export-textures "$DIR/exported_textures"
