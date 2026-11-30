@echo off
rem Writes every texture of your game copy as a PNG, named as the HD texture pack names it, into the
rem exported_textures folder here, for your own upscaler. Upscale them 4x, keep the folders and the file names (and the
rem alpha channel), and put the result in hd_textures\x4 beside the game. More: docs/en/enhanced.md, HD textures.
"%~dp0@APP@.exe" --export-textures "%~dp0exported_textures"
