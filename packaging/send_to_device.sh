#!/bin/sh
# Sends your game data to a phone, a TV or another computer on the same network: open "Receive over the network" on the device, run this, pick the
# device, type the 4-digit code it shows. Nothing is changed on this computer. More: README.txt.
cd "$(dirname "$0")"
./@APP@ --send
echo
printf 'Press Enter to close. '
read -r _
