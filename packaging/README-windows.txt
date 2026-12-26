@TITLE@ - Windows x64
=====================

@TITLE@ is an unofficial, fan-made reimplementation of the engine of Need for Speed: Porsche Unleashed
(PC, 2000). It is not affiliated with, endorsed or sponsored by Electronic Arts, Eden Games or Porsche AG;
all trademarks belong to their owners. No file of the original game is included: you need your own copy.
Licence: GNU GPL v3.0 or later (LICENSE.txt); third-party components: THIRD-PARTY-LICENSES.txt.

Game data: copy GameData and FEData of your installed game into the "game" folder beside the executable
(game/PUT-GAME-DATA-HERE.txt), or set NFS5_GAME_PATH to the installed game's folder.
Start: @APP@.exe
Requirements: Windows 10 or newer, a GPU driver with DirectX 12 or Vulkan.
The first start may show a Windows Firewall prompt: network races use UDP port 9442 - allow private networks.
dxcompiler.dll and dxil.dll beside the executable are the official DirectX Shader Compiler (licences in licenses\dxc):
the DirectX 12 backend compiles shaders with them much faster; without them the game still runs. An Intel integrated
GPU uses DirectX 12 by default; set WGPU_BACKEND=vulkan (or dx12 / gl) to choose the backend by hand.
HD textures from your own upscaler: export_textures.bat writes every texture, named as the pack needs, into the exported_textures
folder here; upscale them 4x keeping the folders and names, put the result in hd_textures/x4 (docs/en/enhanced.md).
Game data to a phone, a TV or another computer on the same network: open "Receive over the network" in the app on the device, then run send_to_device.bat here, pick the device and type the code it shows.
Saves, settings and open-unleashed.log: %APPDATA%\PorscheUnleashed (NFS5_SAVE_DIR overrides).
More: docs/en/install.md in the source repository.


@TITLE@ - Windows x64
=====================

@TITLE@ — неофициальная фанатская реализация движка Need for Speed: Porsche Unleashed (PC, 2000).
Проект не связан с Electronic Arts, Eden Games и Porsche AG; все товарные знаки принадлежат их владельцам.
Файлов оригинальной игры в комплекте нет: нужна своя копия.
Лицензия: GNU GPL v3.0 или новее (LICENSE.txt); сторонние компоненты — THIRD-PARTY-LICENSES.txt.

Данные игры: скопируйте GameData и FEData из установленной игры в папку "game" рядом с программой
(game/PUT-GAME-DATA-HERE.txt) или укажите в NFS5_GAME_PATH папку установленной игры.
Запуск: @APP@.exe
Требования: Windows 10 или новее, драйвер видеокарты с DirectX 12 или Vulkan.
При первом запуске может появиться запрос брандмауэра: сетевые гонки идут через UDP-порт 9442 - разрешите частные сети.
dxcompiler.dll и dxil.dll рядом с программой - официальный DirectX Shader Compiler (лицензии в licenses\dxc):
с ними DirectX 12 компилирует шейдеры намного быстрее; без них игра всё равно работает. Встроенная видеокарта Intel
по умолчанию работает через DirectX 12; WGPU_BACKEND=vulkan (или dx12 / gl) выбирает API вручную.
HD-текстуры своим апскейлером: export_textures.bat выписывает все текстуры с нужными пакету именами в папку exported_textures
рядом; увеличьте их в 4 раза, сохранив папки и имена, и положите результат в hd_textures/x4 (docs/ru/enhanced.md).
Данные игры на телефон, ТВ или другой компьютер в той же сети: нажмите на устройстве «Принять по сети», затем запустите здесь send_to_device.bat, выберите устройство и введите показанный им код.
Сохранения, настройки и open-unleashed.log: %APPDATA%\PorscheUnleashed (NFS5_SAVE_DIR меняет папку).
Подробнее: docs/ru/install.md в репозитории с исходниками.
