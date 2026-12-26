@echo off
rem Sends your game data to a phone, a TV or another computer on the same network: open "Receive over the network" on the device, run this, pick the
rem device, type the 4-digit code it shows. Nothing is changed on this computer. More: README.txt.
start "" /wait "%~dp0@APP@.exe" --send
echo.
pause
