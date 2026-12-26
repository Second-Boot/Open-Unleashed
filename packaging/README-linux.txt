@TITLE@ - Linux @ARCH@
======================

@TITLE@ is an unofficial, fan-made reimplementation of the engine of Need for Speed: Porsche Unleashed
(PC, 2000). It is not affiliated with, endorsed or sponsored by Electronic Arts, Eden Games or Porsche AG;
all trademarks belong to their owners. No file of the original game is included: you need your own copy.
Licence: GNU GPL v3.0 or later (LICENSE.txt); third-party components: THIRD-PARTY-LICENSES.txt.

Game data: copy GameData and FEData of your installed game into the "game" folder beside the executable
(game/PUT-GAME-DATA-HERE.txt), or set NFS5_GAME_PATH to the installed game's folder.
Start: ./run.sh   (or ./@APP@ from this folder)
Runtime packages (Debian / Ubuntu): libasound2 or libasound2t64 (sound), libudev1 (gamepads), libvulkan1 and a
Vulkan driver (mesa-vulkan-drivers or the vendor's), or else OpenGL 3.3 (libegl1 + libgl1-mesa-dri); an X11 or Wayland session. glibc 2.36 or newer.
HD textures from your own upscaler: ./export_textures.sh writes every texture, named as the pack needs, into the exported_textures
folder here; upscale them 4x keeping the folders and names, put the result in hd_textures/x4 (docs/en/enhanced.md).
Game data to a phone, a TV or another computer on the same network: open "Receive over the network" in the app on the device, then run ./send_to_device.sh here, pick the device and type the code it shows.
Network races use UDP port 9442 (open it in the firewall to host).
Saves, settings and open-unleashed.log: $XDG_DATA_HOME/PorscheUnleashed, else ~/.local/share/PorscheUnleashed (NFS5_SAVE_DIR overrides).
More: docs/en/install.md in the source repository.


@TITLE@ - Linux @ARCH@
======================

@TITLE@ — неофициальная фанатская реализация движка Need for Speed: Porsche Unleashed (PC, 2000).
Проект не связан с Electronic Arts, Eden Games и Porsche AG; все товарные знаки принадлежат их владельцам.
Файлов оригинальной игры в комплекте нет: нужна своя копия.
Лицензия: GNU GPL v3.0 или новее (LICENSE.txt); сторонние компоненты — THIRD-PARTY-LICENSES.txt.

Данные игры: скопируйте GameData и FEData из установленной игры в папку "game" рядом с программой
(game/PUT-GAME-DATA-HERE.txt) или укажите в NFS5_GAME_PATH папку установленной игры.
Запуск: ./run.sh   (или ./@APP@ из этой папки)
Пакеты (Debian / Ubuntu): libasound2 или libasound2t64 (звук), libudev1 (геймпады), libvulkan1 и драйвер Vulkan
(mesa-vulkan-drivers или драйвер производителя), а без него OpenGL 3.3 (libegl1 + libgl1-mesa-dri); сеанс X11 или Wayland. glibc 2.36 или новее.
HD-текстуры своим апскейлером: ./export_textures.sh выписывает все текстуры с нужными пакету именами в папку exported_textures
рядом; увеличьте их в 4 раза, сохранив папки и имена, и положите результат в hd_textures/x4 (docs/ru/enhanced.md).
Данные игры на телефон, ТВ или другой компьютер в той же сети: нажмите на устройстве «Принять по сети», затем запустите здесь ./send_to_device.sh, выберите устройство и введите показанный им код.
Сетевые гонки идут через UDP-порт 9442 (откройте его в брандмауэре, если создаёте игру).
Сохранения, настройки и open-unleashed.log: $XDG_DATA_HOME/PorscheUnleashed, иначе ~/.local/share/PorscheUnleashed (NFS5_SAVE_DIR меняет папку).
Подробнее: docs/ru/install.md в репозитории с исходниками.
