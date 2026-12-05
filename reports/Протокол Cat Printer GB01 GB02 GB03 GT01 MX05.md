# Раскрываем протокол Cat Printer: GB01–MX10 и их клоны

**Key finding (BLUF):** Семейство т.н. «Cat Printer» (GB01/GB02/GB03, GT01, MX05/MX06/MX08–MX11, YT01, PD01, X6h и десятки ребрендингов) использует единый проприетарный BLE-протокол с кадром `51 78 CC DD LL LH <payload> CRC8 FF`, сервисом `0xAE30`, характеристикой записи `0xAE01` и уведомлений `0xAE02`, растром 384 точки / 48 байт на строку (LSB-first, 1 = горение) и CRC-8 с полиномом `0x07`. Официальной документации вендора не существует — всё восстановлено реверс-инжинирингом приложения iPrint/Tiny Print и дампами трафика ([meowprint protocol reference](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)); каноническая реализация — [NaitLee `commander.py`](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py). Ключевые ловушки: GB03 требует префикса `12` перед стартовым кадром `A3` и/или RLE-строк `BF`; MX05/MX06/MX08–MX10 страдают `problem_feeding` (подача через 128 пустых строк вместо `A1`); семейство MXW01/V5X несовместимо (`22 21` + растр на `AE03`); YHK работает через Classic Bluetooth RFCOMM, а NIIMBOT — через `55 55 … AA AA`. Надёжного подтверждения окончания печати в базовом протоколе нет — только таймаут и неоднозначный `AE 00`. Ниже — самодостаточный технический справочник с точными байтами, таблицами команд, профилями моделей, обзором библиотек и практическими рекомендациями для Linux/BlueZ.

---

## Что такое Cat Printer и почему модели — это конфигурации, а не разные протоколы

«Cat Printer» — это не бренд и не одна модель, а категория дешёвых карманных термопринтеров (white-label), продаваемых под десятками продавцовских обозначений. Префиксы `GB`, `GT`, `YT`, `MX`, `LY`, `LP`, `JXM` — **обозначения продавцов, и ни один из них не прослежен до конкретной компании**; FCC-Grant, даташиты и упаковка не связывают префикс с заводом, а издатель приложения iPrint — Shenzhen 100cow Technology Co., Ltd (программная компания) ([OpenTLP tiny family](https://opentlp.github.io/table-of-hardware/tiny.html)). OpenTLP перечисляет GT01, MX05, MX06, MX10 с идентичными спецификациями: 384 точки (≈48 мм печатной ширины), 203 dpi (8 точек/мм), монохром, BLE, семейство `tiny` вариант `standard` префикс `51 78`, при этом все четыре помечены «Unverified — transcribed from a catalogue or inferred. Not confirmed against hardware» ([GT01](https://opentlp.github.io/table-of-hardware/generic_gt01.html), [MX05](https://opentlp.github.io/table-of-hardware/generic_mx05.html), [MX06](https://opentlp.github.io/table-of-hardware/generic_mx06.html), [MX10](https://opentlp.github.io/table-of-hardware/generic_mx10.html)). NaitLee/Cat-Printer и MeowPrinterEncoder подтверждают, что GB01/GB02/GB03/GT01/MX05/MX06/MX10 работают на одном и том же наборе UUID и команд ([NaitLee README](https://github.com/NaitLee/Cat-Printer/blob/master/README.md), [MeowPrinterEncoder](https://github.com/at-point-of-sale/MeowPrinterEncoder)).

Железо внутри одинаковых корпусов различается: GB01/GB02/GT01 используют МК Jieli (Zhuhai JieLi) со встроенным BLE, у GT01 маркировка `JL BP02989-56C4`, USB не перечисляется, хотя линии данных разведены ([JJJollyjim/catprinter](https://github.com/JJJollyjim/catprinter), [WerWolv blog](https://werwolv.net/posts/cat_printer/)); у другого экземпляра у друга WerWolv был STM32 с UART-headers — то есть **одинаковый корпус не гарантирует одинаковую прошивку** ([WerWolv blog](https://werwolv.net/posts/cat_printer/)). YHK-C200 — совсем другая платформа: GD32F303 (клон STM32) + модуль BARROT + SPI-flash Fentech, перечисляется по USB как `Print-M200`/`Pintron-M200` (HID) ([JJJollyjim/catprinter](https://github.com/JJJollyjim/catprinter)). MX18 в FCC-декларации — это псевдоним семейства thermal label-принтеров Zhuhai Hengmao (XPRINTER) с FCC ID `2BCBZ-X1`, не имеющий отношения к `51 78` ([FCC ID 2BCBZ-X1](https://fccid.io/2BCBZ-X1), [family declaration PDF](https://fccid.io/m/19320b3e378fa563bc9123eb157fc52bcd2e01d4813db13705689f4036073208.pdf)). Rongta RPP02/RPP02N — 2-дюймовый 48-мм 203-dpi 100 мм/с чековый принтер с ESC/POS, а не cat printer ([manuals.plus Rongta manual](https://manuals.plus/m/28eab1b204dcd91354cd2c83442615315aedeee4de458affb22ebb7260f1e373), [TTSP profile](https://www.scribd.com/document/988766728/TTSP-COMPANY-PROFILE)). Phomemo T02 — 384 точки / 203 dpi, но семейство `phomemo-m-series`, приложения Phomemo/Print Master ([OpenTLP Phomemo](https://opentlp.github.io/table-of-hardware/phomemo.html), [jeffrafter/phomemo](https://github.com/jeffrafter/phomemo)). NIIMBOT — семейство `niimbot` с кадром `55 55 … AA AA` ([OpenTLP NIIMBOT](https://opentlp.github.io/table-of-hardware/niimbot.html), [printers.niim.blue protocol](https://printers.niim.blue/interfacing/proto/)).

«Официальное» приложение зависит от партии/вендора: для GB01–GB03 каталог TiMini приписывает **Tiny Print** (`com.frogtosea.tinyPrint`), а исторический реверс-инжиниринг делался из **iPrint** (`com.frogtosea.iprint`, тот же publisher) ([printer_models.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_models.json), [origins.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/origins.json), [OpenTLP iPrint](https://opentlp.github.io/table-of-hardware/iprint.html), [rbaron.net](https://rbaron.net/blog/2021/08/15/Reverse-engineering-the-cat-printer-bluetooth-protocol), [werwolv.net](https://werwolv.net/posts/cat_printer/)). В каталоге TiMini также значатся Fun Print (`com.fun.mxw`), iBleem (`com.bleem.liugm`), Print Master (`com.project.aimotech.printmaster`), Funny Print (`com.lailaixiong.funnyprint`), Luck Jingle (`com.dingdang.newprint`), NIIMBOT (`com.gengcon.android.jccloudprinter`), Phomemo (`com.quyin.phomemo`) ([origins.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/origins.json)). WalkPrint (`com.yhk.rabbit.print.walkprint`) — подтверждённый компаньон семейства V5X/MXW01 и Classic-Bluetooth YHK ([OpenTLP WalkPrint](https://opentlp.github.io/table-of-hardware/walkprint.html), [fun6400/cat-printer](https://github.com/fun6400/cat-printer)). «Cat Printer», «Memobird», «Goojest» и «Laka» как вендорные приложения для этих моделей в источниках **не подтверждены** ([JJJollyjim/catprinter](https://github.com/JJJollyjim/catprinter), [gb_series notes: gaps](https://github.com/WerWolv/PythonCatPrinter/issues/4)).

### Геометрия печати

Все профили GB (`gb01`, `gb02`, `gb02sh`, `gb03`, `gb03_2`, `gb03ph`, `gb03sl`, `gb04`, `gb05`) имеют `dev_dpi: 200`, `size: 2`, `one_length: 8`, пресет бумаги `default_384r` = `paper_width_px: 384`, `render_width_px: 384` ([printer_profiles.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_profiles.json), [printer_paper_presets.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_paper_presets.json)); NaitLee задаёт `Model.paper_width = 384` для всех классических моделей ([models.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/models.py)). 384 точки при 200 dpi ≈ 48.3 мм; в каталогах встречается номинация 50 мм, а 57/58 мм — это уже_other семьи (MXW01) или внешний диаметр рулона ([README TiMini](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/README.md), [Inkless Studio README](https://raw.githubusercontent.com/Menturan/inkless-studio/main/README.md)). Ширина 576 точек / 300 dpi указывает на другую семью (GT08/GT10/MX03), а не GB ([classic-printers.md](https://raw.githubusercontent.com/Menturan/inkless-studio/main/docs/design/classic-printers.md), [ProxyPrinterService README](https://raw.githubusercontent.com/RobertoMatarrese/ProxyPrinterService/main/README.md)). Шрифтов и штрихкодов протокол не имеет — всё растеризуется на хосте ([MeowPrinterEncoder](https://github.com/at-point-of-sale/MeowPrinterEncoder)).

### Таблица семейств и моделей

| Семейство / префикс | Кадр и канал | Модели | Приложение | Идентификация / оговорки |
|---|---|---|---|---|
| Common/Tiny `51 78` | `AE30` → `AE01` write, `AE02` notify | GB01, GB02, GB04, GT01, MX05/06/08–11, PD01, YT01, MXTP, SC03h | iPrint / Tiny Print | 384 точки, 48 Б/строка, `A2` raw ([meowprint §Protocol families](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [OpenTLP tiny](https://opentlp.github.io/table-of-hardware/tiny.html)) |
| Tiny с префиксом `12` | `12 51 78 A3…` только на старте | GB03, JXM800, LY10/LY11, LP100, CMT-0510, SC03/SC04, GV-MA211 | Tiny Print | `is_new_kind = True`, RLE/`BF`, `can_print_label` ([models.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/models.py), [printer_models.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_models.json)) |
| Extended `51 78` / V5G | `AE01` + `CE`/`CF` LZO, `F2` плотность | часть MX, YT, PD01, X6h | iPrint / NIIMBOT-подобные | группы CF по 20 строк, `A6` может отсутствовать ([meowprint §LZO](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)) |
| MXW01 / V5X | `22 21` на `AE01`, растр на `AE03` | MXW01, X1/X2, C17, MXW-W5, AC695X_PRINT, JK01, KERUI, REKA, BH03 | WalkPrint / Fun Print | **несовместимо** с `51 78`; ACK на каждый пакет; 48-байтовые записи ([OpenTLP v5x](https://opentlp.github.io/table-of-hardware/catprinter-v5x.html), [MXW01 PROTOCOL.md](https://github.com/jeremy46231/MXW01-catprinter/blob/0744587459fbe9644b4a2295c9a3ecb06b12d5cc/PROTOCOL.md)) |
| Classic Bluetooth RFCOMM | SPP, `YHK-XXXX` (XXXX = MAC) | YHK-C200, Print-M200, Pintron-M200 | WalkPrint | не BLE GATT; RFCOMM "insecure" socket ([fun6400/cat-printer](https://github.com/fun6400/cat-printer), [ProxyPrinterService README](https://raw.githubusercontent.com/RobertoMatarrese/ProxyPrinterService/main/README.md)) |
| Другие (не cat) | `55 55 … AA AA`; `phomemo-m-series`; ESC/POS `GS v 0` | NIIMBOT, Phomemo T02/M110/M220/D30, Rongta RPP02 | NIIMBOT / Phomemo / Print Master | несовместимы ([OpenTLP NIIMBOT](https://opentlp.github.io/table-of-hardware/niimbot.html), [OpenTLP Phomemo](https://opentlp.github.io/table-of-hardware/phomemo.html), [dasistdaniel PROTOCOL.md](https://github.com/dasistdaniel/CatPrinter/blob/main/docs/PROTOCOL.md)) |

Имена в BLE-рекламе — обычно модель: наблюдались `GT01` ([rbaron.net](https://rbaron.net/blog/2021/08/15/Reverse-engineering-the-cat-printer-bluetooth-protocol), [lisp3r capture](https://github.com/lisp3r/bluetooth-thermal-printer)), `GB01` ([WerWolv blog](https://werwolv.net/posts/cat_printer/)), `GB02`, `GB03`, `GB05`, `MX10`, `PD01` ([meowprint §Printer names](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [JJJollyjim hardware list](https://github.com/jjjollyjim/catprinter)); TiMini добавляет `GB02SH`, `GB03SH`, `GB03PH`, `GB03SL`, `GB03PL`, `GB06`, `CMT-0510`, `SC03`, `SC04`, `GV-MA211`, `YHK-9B51`, `Pocket Printer` ([printer_models.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_models.json), [rbaron#7](https://github.com/rbaron/catprinter/issues/7)). **Имя — слабый идентификатор**: NaitLee прямо предупреждает не фильтровать по advertised name ([discussion #79](https://github.com/NaitLee/Cat-Printer/discussions/79)), а TiMini документирует, что одно и то же имя (`MX05`, `MX10`, `YT01`) встречается в разных протоколах и различается в вендорском приложении по manufacturer AD-данным (suffix `59`, длины 5/7), которые Web Bluetooth не всегда видит ([docs/catalog.md](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/docs/catalog.md), [docs/protocol.md](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/docs/protocol.md)). DIS-поля могут описывать Bluetooth-модуль, а не принтер ([classic-printers.md](https://raw.githubusercontent.com/Menturan/inkless-studio/main/docs/design/classic-printers.md)).

---

## BLE-транспорт: AE30/AE01/AE02 и почему AF30 — это не GATT

Основной сервис — `0000ae30-0000-1000-8000-00805f9b34fb`; хост пишет команды и растр в write-without-response `0000ae01-0000-1000-8000-00805f9b34fb`; ответы, статус и flow-control приходят по notify `0000ae02-0000-1000-8000-00805f9b34fb` ([NaitLee discussion #79](https://github.com/NaitLee/Cat-Printer/discussions/79), [dropalltables PROTOCOL.md](https://github.com/dropalltables/catprinter/blob/main/PROTOCOL.md), [MeowPrinterEncoder](https://github.com/at-point-of-sale/MeowPrinterEncoder)). 16-битные UUID расширяются стандартным Bluetooth base UUID `0000xxxx-0000-1000-8000-00805F9B34FB`. WerWolv изначально нашёл, что `0000AE10-0000-1000-8000-00805F9B34FB` позволяет прямые read/write, но печать всё равно шла через `AE01` ([WerWolv blog](https://werwolv.net/posts/cat_printer/)). Полный GATT-дамп GT01 (lisp3r) содержит сервис `0xAE30` с характеристиками `0xAE01` (Write Without Response), `0xAE02` (Notify, CCCD `0x2902`), `0xAE03` (Write Without Response), `0xAE04` (Notify, CCCD `0x2902`), `0xAE05` (Indicate, CCCD `0x2902`), `0xAE10` (Read, Write), плюс второй сервис `0xAE3A` с `0xAE3B` (Write Without Response) и `0xAE3C` (Notify, CCCD `0x2902`) ([lisp3r/bluetooth-thermal-printer](https://github.com/lisp3r/bluetooth-thermal-printer), [meowprint §BLE transport](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)); `AE02` используется для ответов на `A3` и `A8`, остальные — неназначены ([bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info)). Приложение iPrint перед печатью включает уведомления на `AE02` и `AE04` и индикации на `AE05` (записи в CCCD `01 00` и `02 00`) ([lisp3r capture](https://github.com/lisp3r/bluetooth-thermal-printer)). Сопряжение (pairing/bonding) для BLE-вариантов не требуется ([meowprint §Connection rules](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [labelburg#336](https://github.com/DL6ER/labelburg/pull/336)); принтер держит только одно соединение, поэтому «Close other printer apps» — реальная рекомендация ([Inkless Studio README](https://raw.githubusercontent.com/Menturan/inkless-studio/main/README.md)). Устройства могут засыпать после простоя ([meowprint §Connection rules](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)).

Некоторые устройства в рекламе объявляют сервис `0xAF30`, а не `0xAE30`: в дампе MX10 `03 03 30 AF 02 01 06`, где `03 03 30 AF` — complete 16-bit service UUID list с `AF30` в little-endian; связь между рекламируемым `AF30` и реальным GATT-составом **не разрешена** ([meowprint §Discovery](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). opuu/cat-printer использует `0xAF38` (44848, `CAT_ADV_SRV`) для discovery и `0xAE30` (44592, `CAT_PRINT_SRV`) для печати ([DeepWiki opuu](https://deepwiki.com/opuu/cat-printer), [getting started](https://deepwiki.com/opuu/cat-printer/2-getting-started)). Другие семейства, встречающиеся в multi-printer-библиотеках — `0x18F0`/`0x2AF1`, `0xFF00`/`0xFF02`, 128-бит `49535343-FE7D-4AE5-8FA9-9FAFD205E455`/`49535343-8841-43F4-A8D4-ECBE34729BB3` ([Thermal_Printer.cpp](https://github.com/bitbank2/Thermal_Printer/blob/master/src/Thermal_Printer.cpp), [printable PROTOCOL.md](https://github.com/cicloid/printable/blob/main/docs/PROTOCOL.md), [aoscarius PROTOCOL.md](https://raw.githubusercontent.com/aoscarius/meowprinter/master/PROTOCOL.md)); часть устройств использует `0000ff00` вместо `0000ae30` ([OpenTLP tiny](https://opentlp.github.io/table-of-hardware/tiny.html)). ADR 0006 проекта zmras предупреждает: даже одна и та же модель MX06 может иметь разные сервисы (`AE30/ae01` против `18f0/2af1`) и разные quality/speed ([ADR 0006](https://github.com/zmras/cat-printer-web/blob/main/docs/adr/0006-hardware-validation-over-docs.md)). MXW01 переиспользует `AE30/AE01/AE02`, но добавляет `AE03` как data channel и是完全 несовместим ([dropalltables PROTOCOL.md](https://github.com/dropalltables/catprinter/blob/main/PROTOCOL.md), [meowprint §MXW01](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)).

**Схема discovery для Linux:** фильтровать по advertised UUID `AF30` ИЛИ `AE30` плюс префикс имени, затем после подключения проверять GATT `AE30/AE01/AE02`; name-only matching прямо не рекомендуется ([meowprint §Discovery](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [NaitLee discussion #79](https://github.com/NaitLee/Cat-Printer/discussions/79)).

### MTU и чанкование

ATT Write Command переносит не более `ATT_MTU − 3` байт значения; при MTU 23 это 20 байт ([meowprint §Transfer size](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). Прошивочные/profile-значения из каталога TiMini (происходят из вендорских приложений) ([meowprint §Transfer size and pacing](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [printer_profiles.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_profiles.json)):

| Модель | Размер записи | Задержка |
|---|---|---|
| GB01 | 63 Б | 6 мс |
| GB02 / GB03 | 83 Б | 6 мс |
| GB05 | 12 Б | 6 мс |
| GT01 | 123 Б | 4 мс |
| MX10 / YT01 / PD01 / MXTP | 63 Б | 6 мс |
| GB02SH / GB03PH / GB03SL (SPP) | 180 Б | 4 мс (GB03SL 10 мс) |

Диапазон по всем конфигурациям: 20–512 байт и 2–30 мс, чаще всего 180 байт / 4 мс ([meowprint §Transfer size](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). В дампе lisp3r iPrint согласовывает MTU 123 и пишет 120-байтовые чанки; один ATT Write Command содержал два кадра: `5178a80001000000ff5178a30001000000ff` ([lisp3r capture](https://github.com/lisp3r/bluetooth-thermal-printer)). rbaron сообщает «MTU: 104» и чанки 101 байт ([rbaron README](https://github.com/rbaron/catprinter)); NaitLee использует `mtu = 200` с задержкой 0.02 с ([NaitLee `printer.py`](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer.py)); OpenTLP указывает максимум 100 байт ([OpenTLP tiny](https://opentlp.github.io/table-of-hardware/tiny.html)), V5X — 48 байт ([OpenTLP v5x](https://opentlp.github.io/table-of-hardware/catprinter-v5x.html)). MX10 принимает 200-байтовые записи с 20 мс (также документировано 25 мс по умолчанию) ([meowprint §Transfer size](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). Без рабочего flow-control 10–25 мс между небольшими записями — отправная точка, но **не универсальное значение**; нельзя предполагать, что Bluetooth-стек сам разобьёт слишком большую запись ([meowprint §Transfer size](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). Adafruit добавила ~5 мс между командами CatGFX на MX06, иначе печать обрывалась ([Adafruit guide](https://learn.adafruit.com/ble-cat-thermal-printer-with-memento.md?view=all)); WerWolv наблюдал заклинивание принтера до перезапуска при слишком быстрой отправке ([WerWolv blog](https://werwolv.net/posts/cat_printer/)). Наконец, пакет `0xBC` с объявленной длиной 513 байт на одном MX10 «съедает» последующие команды и ~8 строк растра ([meowprint §Common frame](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [cataclysm research](https://raw.githubusercontent.com/s8n/cataclysm/main/docs/mx10-cat-printer-research.md)).

---

## Кадр `51 78`: байты, CRC-8 и потоковая сборка

Формат кадра: смещения 0–1 — преамбула `51 78`; 2 — команда `CC`; 3 — направление/тип `DD` (`00` запрос хост→принтер, `01` ответ принтер→хост); 4–5 — длина payload `LL LH`, unsigned little-endian; 6..6+N — payload; затем CRC-8 **только по payload**; затем терминатор `FF` ([meowprint §Common frame](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info)). WerWolv независимо описал то же: Magic0 `0x51`, Magic1 `0x78`, CommandID, AlwaysZero0 `0x00`, Data Size (один байт + ещё `0x00`), Data, DataCRC8, Magic4 `0xFF` ([WerWolv blog](https://werwolv.net/posts/cat_printer/)). KapitanOczywisty фиксирует, что максимальная обнаруженная длина пакета — 4104 байта ([KapitanOczywisty README.MD](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD)). NaitLee ограничивает payload 255 байтами в своём `make_command()`:

```python
# NaitLee commander.py — конструктор кадра
prefix + [0x51, 0x78, cmd, 0x00, payload_size, 0x00] + payload + [crc8(payload), 0xff] + suffix
```

([commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py)). Канонический CC0-конструктор из kitty-printer ([cat-protocol.ts](https://raw.githubusercontent.com/NaitLee/kitty-printer/main/common/cat-protocol.ts)):

```ts
export enum Command { ApplyEnergy=0xbe, GetDeviceState=0xa3, GetDeviceInfo=0xa8,
  UpdateDevice=0xa9, SetDpi=0xa4, Lattice=0xa6, Retract=0xa0, Feed=0xa1,
  Speed=0xbd, Energy=0xaf, Bitmap=0xa2 }
export enum CommandType { Transfer = 0, Response = 1 }
export enum StateFlag { out_of_paper=1<<0, cover=1<<1, overheat=1<<2,
  low_power=1<<3, pause=1<<4, busy=0x80 }

make(command: Command, payload: Uint8Array, type: CommandType = CommandType.Transfer) {
  return new Uint8Array([
    0x51, 0x78, command, type,
    payload.length & 0xff, payload.length >> 8,
    ...payload, crc8(payload), 0xff
  ]);
}
pause  = [0x51,0x78,0xa3,0x01,0x01,0x00,0x10,0x70,0xff];
resume = [0x51,0x78,0xa3,0x01,0x01,0x00,0x00,0x00,0xff];
```

Обратите внимание на расхождение: в kitty-printer pause/resume помечены командой `A3`, тогда как остальные источники ([meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [MeowPrinterEncoder](https://github.com/at-point-of-sale/MeowPrinterEncoder), [commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py)) используют `AE`. Ниже в отчёте используется `AE` как более подтверждённый вариант; обе версии приведены во избежание потери данных.

**CRC-8:** полином `0x07` (генератор `0x107`, x^8+x^2+x+1), начальный регистр `0x00`, без отражения входа/выхода, без финального XOR, старший бит первым, только payload ([meowprint §CRC-8](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [print_format_commands notes](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD)). Тестовые векторы: `00 → 00`, `01 → 07`, `32 → 9E`, `30 00 → F9`; пример кадра `51 78 A4 00 01 00 32 9E FF` ([meowprint §CRC-8](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). Полная таблица на 256 записей — в [commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py) и [rbaron cmds.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/cmds.py).

**Потоковая сборка обязательна:** границы ATT Write Command не совпадают с границами кадров — несколько кадров могут быть в одной записи, а кадр может занимать несколько записей. Пример из дампа GT01: `51 78 A8 00 01 00 00 00 FF 51 78 A3 00 01 00 00 00 FF` ([meowprint §Common frame](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [lisp3r capture](https://github.com/lisp3r/bluetooth-thermal-printer)). Парсер должен буферизовать байты, проверять длину/терминатор/CRC, при некорректном кадре пересинхронизироваться на следующем `51 78` и сохранить хвостовой `51` ([meowprint §Common frame](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). Job ID, номера строк, транзакций и per-row ACK в базовом протоколе **нет**; 2-байтовая длина допускает 65535, но это не безопасный размер payload ([meowprint §Delivery and completion](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). CRC-8 — только детектор ошибок: шифрования и аутентификации нет, растр идёт в открытом виде ([meowprint §Security properties](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)).

**Диалект `12`:** на части GB03/JXM800/LY10/LY11/LP100 только стартовый кадр `A3` снабжён дополнительным байтом `12` спереди: `12 51 78 A3 00 01 00 00 00 FF`; последующие кадры — обычные `51 78` ([commander.py `start_printing_new()`](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py), [meowprint §Protocol families](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). OpenTLP отмечает: драйвер стандартного диалекта подключается и пишет без ошибки к префиксному устройству, но **не печатает** ([OpenTLP tiny](https://opentlp.github.io/table-of-hardware/tiny.html)). Смысл байта `12` (индекс пакета? класс команды?) не документирован ([gb_series gaps](https://github.com/WerWolv/PythonCatPrinter/issues/4)).

**MXW01/V5X** использует другой кадр: `22 21 CC 00 LL LH <payload> CRC FF` (тот же CRC, размер = payload + 8); в уведомлениях байт 3 может быть ненулевым, CRC в уведомлениях не разгадан ([dropalltables PROTOCOL.md](https://github.com/dropalltables/catprinter/blob/main/PROTOCOL.md), [meowprint §MXW01](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)).

---

## Таблица команд и полный сеанс печати

| Команда | Назначение | Payload | Источник / оговорки |
|---|---|---|---|
| `A0` | retract paper (u16le точек, направление tentative) | 2 Б | [commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py), [bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info) |
| `A1` | feed paper, u16le точек; `30 00` = 48 строк | 2 Б | [meowprint §Common command map](https://docs.rs/meowprint/latest/meowprint/protocol/index.html) |
| `A2` | raw bitmap row, обычно 48 Б (384 точки, LSB-first) | 48 Б | [print_format notes](https://docs.rs/meowprint/latest/meowprint/protocol/index.html) |
| `A3` | state query / start printing | `00` | [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html) |
| `A4` | quality/concentration: `31`–`35` (31 худшее, 35 лучшее) **или** `01`/`03`/`05` (01 тёмное, 05 светлое); GB01 = `0x33`; rbaron `0x32` (200 dpi) | 1 Б | [bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info), [rbaron cmds.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/cmds.py) — два несовместимых отображения |
| `A5`, `BC`, `D2` | не проверены | — | [meowprint §Common command map](https://docs.rs/meowprint/latest/meowprint/protocol/index.html) |
| `A6` | lattice start/end, 11 фиксированных байт | 11 Б | [meowprint §A6](https://docs.rs/meowprint/latest/meowprint/protocol/index.html) |
| `A8` | device info query | `00` | [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html) |
| `A9` | update/start (tentative) | `00` | [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html) |
| `AE` | статус/flow control: `10` pause, `00` resume | 1 Б | [meowprint §Status](https://docs.rs/meowprint/latest/meowprint/protocol/index.html) |
| `AF` | thermal energy, u16le `0000`–`FFFF` | 2 Б | [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html) |
| `B2`, `B3` | форматы не описаны | — | [meowprint gaps](https://docs.rs/meowprint/latest/meowprint/protocol/index.html) |
| `BA` | battery query (tentative) | — | [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html) |
| `BB` | probable device ID, на GT01 payload `01` | 1 Б | [lisp3r capture](https://github.com/lisp3r/bluetooth-thermal-printer), [KapitanOczywisty](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD) |
| `BD` | motor/print speed, 1 Б делитель (меньше = быстрее); < 4 на одном экземпляре останавливает подачу; `Speed [lines/s] = 2304 / DIVIDER`, ненадёжно < 8 и > 192 | 1 Б | [commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py), [KapitanOczywisty](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD) |
| `BE` | print mode: `00` image, `01` text, `02` tattoo, `03` label; опционально 2-й байт grayscale (Gray8=`00`, Gray16=`01`); с S8N/cataclysm — `0=image, 1=text` | 1–2 Б | [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [cataclysm research](https://raw.githubusercontent.com/s8n/cataclysm/main/docs/mx10-cat-printer-research.md) |
| `BF` | RLE bitmap row | ≤48 Б | [rbaron blog](https://rbaron.net/blog/2021/08/15/Reverse-engineering-the-cat-printer-bluetooth-protocol) |
| `CE` / `CF` | LZO 1-bpp / 4-bpp raster (raw len u16le, compressed len u16le, MiniLZO) |переменная | [meowprint §LZO](https://docs.rs/meowprint/latest/meowprint/protocol/index.html) |
| `D3` | temperature query | — | [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html) |
| `F2` | V5G density `01 <density 1–200>` | 2 Б | [meowprint §V5G](https://docs.rs/meowprint/latest/meowprint/protocol/index.html) |

Точные «решёточные» кадры (A6, CRC уже включён) ([meowprint §A6](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py)):

- старт: `51 78 A6 00 0B 00 AA 55 17 38 44 5F 5F 5F 44 38 2C A1 FF`
- конец: `51 78 A6 00 0B 00 AA 55 17 00 00 00 00 00 00 00 17 11 FF`

`AA 55 17` — **префикс полезной нагрузки A6, а не статусный кадр**; пользовательская гипотеза о «статусных кадрах `AA 55`» — ошибочная атрибуция ([meowprint §A6](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info)). Комбинаций `AA 55 33` / `AA 55 44` в проверенных источниках нет: `0x33` — payload `A4`, `0x44` — байт 4 payload A6 ([print_format notes §Q2](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD)).

**Полный сеанс GT01 (одна прошивка, CRC валидны)** ([meowprint §Complete GT01-style job](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [lisp3r capture](https://github.com/lisp3r/bluetooth-thermal-printer)):

```
51 78 A3 00 01 00 00 00 FF                              (A3 state query)
51 78 A4 00 01 00 33 99 FF                              (A4 quality 3)
51 78 A6 00 0B 00 AA 55 17 38 44 5F 5F 5F 44 38 2C A1 FF  (lattice start)
51 78 AF 00 02 00 E0 2E 89 FF                           (energy 12000 = 0x2EE0 LE)
51 78 BE 00 01 00 00 00 FF                              (image mode)
51 78 BD 00 01 00 1E 5A FF                              (speed 30)
51 78 BF 00 04 00 7F 7F 7F 03 A8 FF                     (blank leading row)
N × 51 78 A2 00 30 00 <48 bytes> <CRC> FF               (raster rows)
51 78 BF 00 04 00 7F 7F 7F 03 A8 FF                     (blank trailing row)
51 78 BD 00 01 00 19 4F FF                              (feed speed 25)
51 78 A1 00 02 00 30 00 F9 FF                           (feed 48 rows) ×2
51 78 BD 00 01 00 19 4F FF
51 78 A6 00 0B 00 AA 55 17 00 00 00 00 00 00 00 17 11 FF  (lattice end)
51 78 A3 00 01 00 00 00 FF                              (final state query)
```

Подготовка перед этим в дампе iPrint: после включения CCCD и согласования MTU 123 — `5178a80001000000ff5178a30001000000ff` (A8 + A3 одной записью) и `5178bb0001000107ff` (BB) ([lisp3r capture](https://github.com/lisp3r/bluetooth-thermal-printer)). Статья X6h независимо документирует ту же структуру и порядок ([X6h ARTICLE.md](https://tildeforge.dev/gigog27/thermal-printer/src/branch/main/ARTICLE.md)).

Варианты последовательностей других реализаций:

- **rbaron:** `A3` → `A4 32` → `AF FFFF` → `BE` → lattice start → строки → `BD 19` → `A1 30 00` ×3 → lattice end → `A3` ([rbaron cmds.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/cmds.py)).
- **NaitLee `_prepare()`:** A3, `start_printing()` (`12 51 78 A3…` для new-kind), A4=50, `BD 32`, optional AF, BE=1, A9, flush, A6 start; `_finish()`: A6 end, `BD 08`, A1 128 строк или 128 пустых A2 (для problem_feeding), A3, flush ([commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py), [printer.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer.py)).
- **V5G:** optional `F2`, A3, A4, A6 start, AF, BE, `BD 0A`, строки A2 или CF-полосы, `BD 19`, A1, A6 end, A3, A3 ([meowprint §V5G](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)).
- **aoscarius:** `A8` → `BB 01` → `A3` → `A4 [52]` → lattice → `AF` → `BE` → `BD` → строки → speed → feed → lattice end → state, с MSB-first упаковкой ([PROTOCOL.md](https://raw.githubusercontent.com/aoscarius/meowprinter/master/PROTOCOL.md)).
- **cataclysm MX10:** subscribe AE02 → A3 → A4 32 → BD → AF u16 → BE → A9 → lattice → A2 → lattice end → speed 8 + feed → A3 ([research doc](https://raw.githubusercontent.com/s8n/cataclysm/main/docs/mx10-cat-printer-research.md)).
- **MXW01/V5X:** optional A2 intensity (`0x5D` reference), A1 status query, A9 start с payload `<line_count u16le> 30 00`, ждать ACK (первый байт payload 0 = принято), поток растра на `AE03`, `AD` flush, ждать `AA` completion ([dropalltables PROTOCOL.md](https://github.com/dropalltables/catprinter/blob/main/PROTOCOL.md), [meowprint §MXW01](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)).

Пустые строки в начале/конце выносят артефакты запуска за область печати; их количество зависит от модели ([meowprint §Inferences](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). Существуют два порядка завершения: (A) подача внутри сессии A6 (GT01) и (B) сначала закрыть решётку, затем `BD 08`, `A1`, `A3` ([meowprint §Inferences](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). «Рукопожатие» — не криптографическое: это подписка на CCCD + A8/A3/BB ([meowprint §Inferences](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). Энергия: GT01 image 12000; типичные image 5000/7500/10000/12000; text 8000/10000; пресеты light/normal/dark `0x2000`/`0x4000`/`0x6000`; на одном варианте по умолчанию ~`0x3000`; максимум `FFFF`. Универсально безопасного диапазона нет — **не перебирайте значения вслепую на незнакомом железе** ([meowprint §Energy and speed](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)).

---

## Растровые данные: 48 байт на строку, LSB-first, RLE и LZO

Сырая строка — 48 байт (384 точки), **левая точка = младший бит (bit 0)** каждого байта, `1 = горение (чёрный)`, `0 = не печать`; кадр `51 78 A2 00 30 00 <48 bytes> <CRC8> FF` ([meowprint §Raster image format](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [BitBank wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info), [KapitanOczywisty](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD)). Ни ширины, номера строки, номера задания в кадре нет ([meowprint §Raster](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). Если источник даёт MSB-first, нужен reverse bits через 256-элементную таблицу — NaitLee применяет `reverse_bits()` перед `A2` ([commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py)); альтернатива — сразу упаковывать LSB-first, как `byte_encode()` у rbaron ([cmds.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/cmds.py)). Если в исходнике 1 = белый — инвертировать ([meowprint §Raster](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). `PRINT_WIDTH = 384` ([rbaron cmds.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/cmds.py)).

**RLE `BF`:** каждый байт = `(color_bit << 7) | length`, где bit 7 — цвет (1 чёрный), биты 0–6 — длина 1–127; 37 белых точек → `(1<<7)|37 = 0xA5` ([rbaron blog](https://rbaron.net/blog/2021/08/15/Reverse-engineering-the-cat-printer-bluetooth-protocol)); пустая строка 384 точек = `7F 7F 7F 03` ([meowprint §RLE](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [KapitanOczywisty](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD)). Сумма длин обязана равняться длине строки, иначе payload игнорируется или трактуется как bitmap ([KapitanOczywisty](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD)). rbaron выбирает RLE, если `len(encoded) <= PRINT_WIDTH // 8` (48), иначе raw `A2`; CatGFX/Cat-Printer делают то же ([rbaron cmds.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/cmds.py), [CatGFX.cpp](https://raw.githubusercontent.com/TheNitek/CatGFX/master/src/CatGFX.cpp)). Поддержка `A2` **не подразумевает** поддержку `BF` — опция `compress: false` в MeowPrinterEncoder для принтеров, отвергающих `BF` ([meowprint §RLE](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [MeowPrinterEncoder](https://github.com/at-point-of-sale/MeowPrinterEncoder)).

**LZO `CE`/`CF`:** Extended-прошивки X6h/V5G: payload `<raw length u16le> <compressed length u16le> <MiniLZO bytes>`; CF = 4-bpp/16 цветов, 2 пикселя на байт (младший полубайт первым), LZO1x_1, максимум 4095 неcompressed байт на пакет ≈ 21 строка; V5G группирует CF в полосы по 20 строк ([KapitanOczywisty](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD), [meowprint §LZO](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). zlib-вариант гипотетичен и не подтверждён ([meowprint §LZO](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). NaitLee `draw_compressed_bitmap()` — пока stub, просто вызывает `draw_bitmap()`, а флаг `is_new_kind` выставлен только для GB03 ([commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/commander.py), [models.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/models.py)).

**Дизеринг** выполняется на хосте после ресайза до ровно 384 px, принтер ничего не дизерит ([print_format notes §Q5](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/img.py)). rbaron предлагает `mean-threshold`, `floyd-steinberg` (по умолчанию), `atkinson`, `halftone`, `none` ([rbaron README](https://github.com/rbaron/catprinter)). Floyd–Steinberg: стандартная error diffusion `7/16` вправо, `3/16` вниз-влево, `5/16` вниз, `1/16` вниз-вправо, порог `> 127`; Atkinson: шесть соседей по `1/8`; halftone: 4×4 квадраты, `jump=4`, `alpha=3`, радиус `int(alpha * intensity * side/2)` ([rbaron img.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/img.py)). NaitLee использует ImageMagick `-dither FloydSteinberg -monochrome` и PBM P4 ([printer.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer.py)); opuu — none/threshold/Bayer/Floyd/dot ([opuu README](https://github.com/opuu/cat-printer)); cataclysm — 13 алгоритмов, включая Burkes, Sierra, Stucki, Jarvis–Judice–Ninke, Bayer 4×4/8×8 ([s8n/cataclysm](https://github.com/s8n/cataclysm)). Алгоритм бинаризации в фирменном iPrint не документирован ([print_format gaps](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/img.py)).

**Подача бумаги:** `A1` (u16le число точечных строк) либо пустые `A2` (48 нулевых байт), `A0` — ретракт; команды rezki нет, бумага отрывается вручную ([BitBank wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info), [meowprint §Feed](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [rbaron cmds.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/cmds.py)). `BD` задаёт скорость подачи (меньше = быстрее) и перед финальной подачей переключается на `0x19` ([BitBank wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info)). Для GB `post_print_feed_count: 2` ([printer_profiles.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_profiles.json)); в GT01-примере — 2× `A1 30 00` = 96 строк ([meowprint §Complete job](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)); rbaron — 3×48 = 144 ([rbaron cmds.py](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/cmds.py)); NaitLee — 128 ([printer.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer.py)). MX05/MX06/MX08/MX09/MX10: 128 пустых строк как альтернатива `A1` ([meowprint §Print job](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). Частичная подача — любое u16le (например `0x18` = 24 строки ≈ 3 мм) ([meowprint §Feed](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)).

---

## Статусы, битовые маски и проблема завершения печати

Статус запрашивается `A3` (payload `00`), ответ приходит уведомлением на `AE02` как кадр `51 78 A3 01 …` ([KapitanOczywisty](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD), [print_format notes §Q6](https://github.com/dasistdaniel/CatPrinter/blob/main/docs/PROTOCOL.md)). BitBank документирует 1–3 байта payload; байт 0 — битовая маска ([bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info)):

| Бит | Значение | Источник |
|---|---|---|
| `0x01` | нет бумаги / дверца открыта (paper sensor) | [bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info) |
| `0x02` | крышка открыта (cover) | [bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info) |
| `0x04` | головка перегрета (head hot) | [bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info) |
| `0x08` | низкий заряд батареи | [bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info) |
| `0x10` | pause / буфер полон (в `AE`); в части исходников — зарядка | [meowprint §Status](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [classic-printers.md](https://raw.githubusercontent.com/Menturan/inkless-studio/main/docs/design/classic-printers.md) |
| `0x80` | busy (идёт печать) | [bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info) |

Примеры ответов `A3` ([bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info)):

- `51 78 A3 01 03 00 00 11 25 B9 FF` — норма, включён
- `51 78 A3 01 03 00 00 10 25 AC FF` — норма после ошибки
- `51 78 A3 01 03 00 01 1B 25 50 FF` — дверца открыта / нет бумаги

`03 00` здесь означает 3 байта payload (`00 11 25` и т.п.); байты 2 и 3 не расшифрованы ([meowprint §Inferences](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). ESP32-реализация парсит `notif_data[0]==0x51, [1]==0x78, [2]==0xa3` и считает «paper empty» при ненулевом `notif_data[6]` ([renzenicolai/catprinter-test main.c](https://github.com/renzenicolai/catprinter-test/blob/main/main/main.c)). Пример ответа `A8` с ASCII «1.1.2»: `51 78 A8 01 10 00 23 00 03 31 2E 31 2E 32 00 00 00 00 00 00 00 00 A3 FF`; у PD01 — версия «1.0.11» ([bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info), [meowprint §Common command map](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)).

**Flow control:** пауза `51 78 AE 01 01 00 10 70 FF`, возобновление `51 78 AE 01 01 00 00 00 FF` ([meowprint §Status and flow control](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [MeowPrinterEncoder](https://github.com/at-point-of-sale/MeowPrinterEncoder), [commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py)). После `10` прекратить запись; `00` означает «есть место в буфере», **не** физическое завершение ([meowprint §Status](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). NaitLee при паузе спит 0.2 с между записями ([printer.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer.py)); kitty-printer ставит 100 ms poll и 20 ms между flush ([cat-protocol.ts](https://raw.githubusercontent.com/NaitLee/kitty-printer/main/common/cat-protocol.ts)). Флаги следует интерпретировать только после валидации всей рамки (длина, терминатор, CRC, команда, направление) — нельзя сравнивать всё уведомление с фиксированной строкой ([meowprint §Status](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). Маски `A3` и `AE` концептуально совпадают, но это разные типы сообщений ([meowprint §Inferences](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)).

**Завершение печати — слабое место.** Per-row ACK, job ID, универсального cancel и запроса буфера нет; нулевой `AE` после end-последовательности неоднозначен (то же resume); доступен только таймаут ([meowprint §Delivery and completion](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). PD01-документация называет «Print complete» тот же кадр `5178ae0101000000ff` ([rhnvrm PD01 protocol](https://github.com/rhnvrm/catprinter/blob/master/docs/pd01-protocol.md)). pdb-print#22 считает задание завершённым по приходу buffer-empty после busy ([francisrath/pdb-print#22](https://github.com/francisrath/pdb-print/pull/22)). Референсные времена ожидания: scan 4–10 с, connect 5–10 с, pause/full 15 с, перегрев 60 с, completion signal 30 с, timed wait 3 с ([meowprint §Reference wait times](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). На одном MX10 `A3` не отвечает во время задания, поэтому ACK-flow-control отказывает ([cataclysm research](https://raw.githubusercontent.com/s8n/cataclysm/main/docs/mx10-cat-printer-research.md)). Соединение рекомендуется держать открытым в течение ожидания и **не пересекать задания** ([meowprint §Complete job gaps](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). У MXW01 есть явное уведомление `AA` после `AD` flush ([dropalltables PROTOCOL.md](https://github.com/dropalltables/catprinter/blob/main/PROTOCOL.md)); его статус `A1`: смещения 6 = состояние (0 standby), 9 = батарея, 10 = температура, 12 = общий флаг (0 OK), 13 = код ошибки (1/9 нет бумаги, 4 перегрев, 8 низкая батарея) ([meowprint §MXW01](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). Команды MXW01: `A1` status, `A2` intensity, `A9` start (первый байт payload 0 = принято), `AD` flush, `AA` complete, `AB` battery, `B1` version, `B0` type, `A7` count, `AC` cancel (tentative) ([dropalltables PROTOCOL.md](https://github.com/dropalltables/catprinter/blob/main/PROTOCOL.md)); CLI [MaikelChan/CatPrinterBLE](https://github.com/MaikelChan/CatPrinterBLE/) показывает battery/paper/temperature/state ([PacoChan article](https://pacochan.net/software/cat-printer-ble/)).

---

## Различия между моделями и прошивками: где ломаются драйверы

Профили из каталога TiMini, выведенные из вендорских приложений ([printer_profiles.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_profiles.json), [printer_models.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_models.json)):

| Профиль | Чанк / задержка | Speed image/text | Energy image (low/mid/high) | Кодирование | ID / SPP / label | back_paper_num |
|---|---|---|---|---|---|---|
| `gb01` | 63 Б / 6 мс | 35 / 25 | 8000/12000/17500 | `tiny_raw` | false / false / false | 0 |
| `gb02` | 83 Б / 6 мс | 26 / 25 | 8600/12000/16000 | `tiny_raw` | false / false / false | — |
| `gb03` | 83 Б / 6 мс | 30 / 10 | 7500 | `tiny_rle` | true / false / true (`label_value "1"`) | 45 |
| `gb03_2` (`GB03`/`GB06`) | — | 10 / 10 | 9000 image / 8000 text | `tiny_rle` | true / false / true | 45 |
| SPP: `gb02sh`, `gb03ph`, `gb03sl` | 180 Б / 4 мс (SL 10 мс) | — | 7000/9500; 9500/9500; 5000/8000 | `tiny_rle` | true / **true** / true | 40 |
| `gb04` | как gb02 | — | — | raw | true / false / — | — |
| `gb05` | 123 Б | — | 10000/12000 | RLE | true / false / — | — |

У NaitLee `is_new_kind = True` только для GB03, `problem_feeding = True` для MX05/MX06/MX08/MX09/MX10 ([models.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/models.py)). GB03 использует RLE и старт с `12`; GB01/GB02 — raw `A2` ([gb_series notes](https://raw.githubusercontent.com/Menturan/inkless-studio/main/docs/design/classic-printers.md)).

Типичные поломки, зафиксированные в issue-трекерах: владелец GB03 с кодом для GB01 — «печати нет, бумага подаётся до конца» ([WerWolv/PythonCatPrinter#3](https://github.com/WerWolv/PythonCatPrinter/issues/3)); затемнение на GB03 не работает в server mode, хотя iPrint затемняет ([NaitLee#42](https://github.com/NaitLee/Cat-Printer/issues/42)), а параметр Strength на максимальном значении даёт `TypeError` ([NaitLee#107](https://github.com/NaitLee/Cat-Printer/issues/107)); на части GB02 `cmd_feed_paper`, `cmd_set_energy` и dark mode не влияют на вывод ([rbaron/catprinter#36](https://github.com/rbaron/catprinter/issues/36), [GB02 compatibility issue](https://github.com/NaitLee/Cat-Printer/issues)); MX06 останавливается посреди изображения без задержек ([Adafruit guide](https://learn.adafruit.com/ble-cat-thermal-printer-with-memento.md?view=all)); на MX10 плотные задания при низком заряде коррелируют с ресетами ([meowprint §Energy and speed](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [cataclysm research](https://raw.githubusercontent.com/s8n/cataclysm/main/docs/mx10-cat-printer-research.md)); GB02 перестал обнаруживаться на ядре Linux 6.4.x с Intel BT (BlueZ 5.66) — винят прошивку Intel ([NaitLee#73](https://github.com/NaitLee/Cat-Printer/issues/73)). **Подтверждённого случая, чтобы «новая прошивка сломала старую библиотеку», нет** — расхождения объясняются изначально разными профилями моделей ([gb_series §Inferences](https://github.com/NaitLee/Cat-Printer/issues/107)). В то же время ADR 0006 и cataclysm документируют реальные прошивочные регрессии/особенности 2026 года на MX06/MX10: разные UUID у одной модели и «съедающий» кадр `0xBC` ([ADR 0006](https://github.com/zmras/cat-printer-web/blob/main/docs/adr/0006-hardware-validation-over-docs.md), [cataclysm research](https://raw.githubusercontent.com/s8n/cataclysm/main/docs/mx10-cat-printer-research.md)) — эти два утверждения в заметках сосуществуют, и научная честность требует привести оба.

Ещё одна ловушка — `AF` little-endian: часть старых библиотек использовала big-endian и получала неверную плотность ([classic-printers.md](https://raw.githubusercontent.com/Menturan/inkless-studio/main/docs/design/classic-printers.md)). `A4` имеет два несовместимых отображения, поэтому `0x33` GB01 вне диапазона для `01/03/05` ([meowprint §A4](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). Заголовки уведомлений на расширенных прошивках могут иметь ненулевой байт 3 ([KapitanOczywisty](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD)). Нет команды negotiation возможностей; совпадение имени или UUID не доказывает совместимость, а сравнение имён может быть чувствительно к регистру (X6h против X6H) ([meowprint §Identification limits](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)).

---

## Экосистема библиотек: что выбрать под Linux

Экосистема зрелая, но фрагментированная: два долгоживущих референса — `NaitLee/Cat-Printer` (~664 звезды, наиболее полный кроссплатформенный набор) и `rbaron/catprinter` (~862, чистая минимальная реализация), плюс волна 2025–2026 Web Bluetooth PWA/SDK ([software_ecosystem notes §Q1](https://relatedrepos.com/gh/NaitLee/Cat-Printer)). Сводная таблица (язык / модели / обнаружение / лицензия / состояние) ([comparative table](https://github.com/NaitLee/Cat-Printer)):

| Репозиторий | Язык / BLE-стек | Модели | Обнаружение / особенности | Лицензия / состояние |
|---|---|---|---|---|
| [WerWolv/PythonCatPrinter](https://github.com/WerWolv/PythonCatPrinter) | Python / Bleak | GB01 | CRC8-таблица из APK, A0/A1/A2/A4/AF/BE, 40 мс/строка | MIT, 2021, спящий |
| [rbaron/catprinter](https://github.com/rbaron/catprinter) | Python / Bleak | GT01, GB02, GB03 | имя/адрес или автодискавери по сервису; A2/BF, 5 дизерингов, energy 0–FFFF | MIT, активен до 2026 |
| [NaitLee/Cat-Printer](https://github.com/NaitLee/Cat-Printer) | Python / Bleak + Web UI/Android/CUPS | GB01/02/03, GT01, YT01, MX05/06/08/09/10/11, MXTP, PD01, SC03h | реестр префиксов `models.py`, unknown-device test, MX feed workaround, GB03 compression | GPL-3.0 (+CC0 части), активен до 2026; автор: «some info should be treated historical» |
| [NaitLee/kitty-printer](https://github.com/NaitLee/kitty-printer) | TypeScript / Web Bluetooth (Deno+Preact) | GB/MX (`isNewModel = GB03/MX*`) | CC0 `cat-protocol.ts`: конструктор кадра, флаги, pause/resume, MTU 200 | AGPL-3.0 приложение / CC0 протокол, 2025 |
| [opuu/cat-printer](https://github.com/opuu/cat-printer) | TypeScript SDK / Web Bluetooth, npm `@opuu/cat-printer` | GB01/02/03, GT01, YT01, MX05/06/08/10, X5 | discovery `0xAF38`, печать `0xAE30`; 5 дизерингов, очередь | AGPL-3.0, 2025, демо https://opuu.github.io/cat-printer/ |
| [s8n/cataclysm](https://github.com/s8n/cataclysm) | Svelte 5 + TS PWA | MX10 family (GB01/02, GT01, MX*) | 13 дизерингов, PDF, hardware-verified quirks (`0xBC` trap, brownout, pre-feed) | MIT, 2026 |
| [zmras/cat-printer-web](https://github.com/zmras/cat-printer-web) | React 19 + strict TS PWA | MX06/GB01 family | Floyd–Steinberg, FixedDelay + NotifyAck pacing, ADR | см. LICENSE repo, 2026 |
| [aoscarius/meowprinter](https://github.com/aoscarius/meowprinter) | Vanilla HTML/JS / Web Bluetooth | GB01/02/03, MX05/06/08/10 | свой PROTOCOL.md: `BB` init, MSB-first packing, 20-байтовый MTU | GPL-3.0, 2026 |
| [piger/gattoprint](https://github.com/piger/gattoprint) | Go / TinyGo `go-ble/ble` | generic | `go install github.com/piger/gattoprint@latest`; Debian 11/RPi4/macOS | MIT, 2022–2025 |
| [the6p4c/catteprinter](https://github.com/the6p4c/catteprinter) | Rust / btleplug | GB02 | Windows verified; на Linux сломан (нет dbus property-change) | ~2021–2025 |
| [Dejniel/TiMini-Print](https://github.com/Dejniel/TiMini-Print) | Python GUI+CLI | 100+ моделей incl. все перечисленные | каталог клонов, packet-level эмуляция вендорских приложений, `--serial` export | Apache-2.0, очень активен 2026 |
| [elyez-dev/MeowPrinter](https://github.com/elyez-dev/MeowPrinter) | Python FastAPI + Preact + Android | PD01, GB01/02/03, GT01, MX05/06/08 | GB03 compressed start, MX feed quirk, QR/barcode | 2026 |
| [thiagokokada/MeowPrinter](https://github.com/thiagokokada/MeowPrinter) | Kotlin/Java Android | GB01/02/03, GT01, YT01, MX05/06/08/10, C9 | BLE adv name, Markdown/QR, исключает YHK | GPL-3.0, 2026 |
| [MaikelChan/CatPrinterBLE](https://github.com/MaikelChan/CatPrinterBLE) | C#/.NET 8 CLI | **только MXW01** | 1bpp/4bpp, Bayer2–16, Floyd, телеметрия | MIT, 2025 |
| [bitbank2/Thermal_Printer](https://github.com/bitbank2/Thermal_Printer) | C++ Arduino (ESP32/nRF52/Nano BLE 33) | PeriPage+, cat, PT-210, MTP-3 | автоопределение по имени, RAM-буфер | Apache-2.0, 2020–2025 |
| [TheNitek/CatGFX](https://github.com/TheNitek/CatGFX) | C++ ESP32 Adafruit_GFX | GT01, GB01, GB02, MX09, MX10 | RLE + raw, mirror table, `0000AE30` | Unlicense, 2021 |
| [Mywk/iPrintUtility](https://github.com/Mywk/iPrintUtility) | C#/.NET Windows (WebView2) | GB01 и клоны GB02/03/04, LY01-03, AI01, GT01, MX10XW001 | GUI | 2026 |
| [JJJollyjim/catprinter](https://github.com/JJJollyjim/catprinter) | docs hub | GB01/02, GT01, YHK-C200 | фото железа, связи реализаций | docs, 2022 |
| [bleprinter (PyPI)](https://pypi.org/project/bleprinter) | Python (bleak + opencv), Python ≥3.13 | generic cat | text-oriented | AGPL-3.0+, 2025 |
| [purrint (PyPI)](https://pypi.org/project/purrint) | Python lib+CLI (bleak), Python ≥3.9 | 107 моделей incl. MX10/MX06/GB01/MXW01 | name probe + protocol probing, 6 дизерингов, симулятор, MX10 V5G hardware-verified | MIT, 2026 |
| [howard/home-assistant-catprinter](https://github.com/howard/home-assistant-catprinter) | HACS (на базе rbaron) | BLE cat printers | auto-discovery, `print_image`/`print_text` | MIT, 2026 |
| [taylorcoffelt/hass-coreinnovations](https://github.com/taylorcoffelt/hass-coreinnovations) | HACS, ESPHome BT proxy | CTP500/M02 (MX family) | 200-байт write-with-response, blank-row feed, полные заметки по протоколу | 2026 |
| [dslytech/ha-timini-print-addon](https://github.com/dslytech/ha-timini-print-addon) | HA add-on вокруг TiMini CLI | как TiMini | HTTP server; отмечает проблемы Bleak/BlueZ на Linux | 2026 |
| [cicloid/printable](https://github.com/cicloid/printable) | Rust sans-IO → WASM, macOS CLI/HTTP/AirPrint | LX-D02/X6/X6h | name или сервис `0xAF30`, `--model` | 2026 |

Home Assistant: три независимых кастомных интеграции, официальной core-интеграции по состоянию на 2026-12 нет ([HA community](https://community.home-assistant.io/t/cat-printer-custom-integration/1025545)). Web Bluetooth работает в Chrome/Edge/Opera/Brave, не работает в Safari/Firefox; на iOS — только Bluefy ([kitty-printer](https://github.com/NaitLee/kitty-printer), [cataclysm](https://github.com/s8n/cataclysm)). Flutter/Dart: cat-протокольного пакета не найдено, `flutter_thermal_printer` и др. — generic ESC/POS ([pub.dev flutter_thermal_printer](https://pub.dev/packages/flutter_thermal_printer), [thermal_printer_flutter](https://pub.dev/packages/thermal_printer_flutter)). Gitee: только generic BLE ESC/POS-проекты ([bigmanLau/wx_ble_print_express](https://gitee.com/bigmanLau/wx_ble_print_express)). Новая волна реализаций часто AI-assisted с переменным качеством硬件-проверки; cataclysm и zmras выделяются задокументированной валидацией ([software_ecosystem §Inferences](https://github.com/s8n/cataclysm)).

**Рекомендация по выбору bases:** для Linux-драйвера — `NaitLee/Cat-Printer` (`models.py` + `printer_lib`) как самый широкий по покрытию моделей и проверенный в бою; CC0 `cat-protocol.ts` из kitty-printer — самый чистый переносимый протокольный core; `TiMini-Print` — лучший по поддержке каталог; `rbaron` — эталон минимализма и RLE ([software_ecosystem §Inferences](https://github.com/Dejniel/TiMini-Print)). Лицензии: MIT (WerWolv, rbaron, gattoprint, cataclysm, MaikelChan, purrint, HA howard), GPL-3.0 (NaitLee, aoscarius, thiagokokada, Caeden01), AGPL-3.0 (kitty-printer app, opuu SDK, bleprinter), CC0 (`cat-protocol.ts`, части Cat-Printer), Apache-2.0 (TiMini, bitbank2), Unlicense (CatGFX) ([license inventory](https://pypi.org/project/bleprinter)).

---

## Практическая реализация на Linux: BlueZ/D-Bus, bleak и типовые ошибки

Лучший-desktop путь — Python + Bleak через BlueZ/D-Bus ([software_ecosystem §Inferences](https://github.com/NaitLee/Cat-Printer)). Коннект: scan → выбрать устройство → connect GATT **без pairing** → discover services → записать `01 00` в CCCD `0x2902` характеристики `0xAE02` → только потом слать команды ([meowprint §Connection rules](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [lisp3r capture](https://github.com/lisp3r/bluetooth-thermal-printer)). При необходимости дублировать подписку на `AE04`/`AE05`, как iPrint ([lisp3r capture](https://github.com/lisp3r/bluetooth-thermal-printer)). Безопасная стратегия чанкования: согласовать максимальный MTU, но резать записи до `min(ATT_MTU−3, модельный reference size)`, выдерживать модельную задержку и блокироваться на `AE 10` до `AE 00` ([meowprint §Inferences](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)). Для описанных моделей разумный старт — MTU 123, чанки ≤ 100–120 Б, 4–6 мс плюс 20 мс между flush; при MX10 с 200-байтовыми записями — 20 мс ([meowprint §Transfer size](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [cataclysm research](https://raw.githubusercontent.com/s8n/cataclysm/main/docs/mx10-cat-printer-research.md), [cat-protocol.ts](https://raw.githubusercontent.com/NaitLee/kitty-printer/main/common/cat-protocol.ts)). Rollover-таймеры: scan 4–10 с, connect 5–10 с, pause 15 с, overheat 60 с, completion 30 с, timed wait 3 с ([meowprint §Reference wait times](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)).

Типовые проблемы и решения:

| Симптом | Причина | Решение |
|---|---|---|
| Подключается, пишет без ошибки, но нет печати; бумага идёт до конца | GB03/JXM800/LY10 требуют `12 51 78 A3…` и/или RLE `BF` | попробовать префикс `12` и `BF`, profiles `is_new_kind` ([OpenTLP tiny](https://opentlp.github.io/table-of-hardware/tiny.html), [WerWolv#3](https://github.com/WerWolv/PythonCatPrinter/issues/3)) |
| CORRUPT / бледная печать на MX10 | кадр `0xBC` с длиной 513 «съедает» конфиг и ~8 строк; канал `AE03` не тот | не слать `0xBC`; переподключаться перед каждым заданием ([cataclysm research](https://raw.githubusercontent.com/s8n/cataclysm/main/docs/mx10-cat-printer-research.md)) |
| Короткая/оборванная печать, хост завис | слишком быстрая отправка без пауз | задержки 5 мс между командами (CatGFX), 20 мс между flush, уважать `AE 10` ([Adafruit guide](https://learn.adafruit.com/ble-cat-thermal-printer-with-memento.md?view=all), [WerWolv blog](https://werwolv.net/posts/cat_printer/)) |
| `A1` не подаёт бумагу на MX05/06/08–10 | `problem_feeding` | 128 пустых `A2` строк вместо `A1` ([models.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/models.py), [meowprint §Print job](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)) |
| Вечная подача бумаги | неверный `BD` (<4 останавливает подачу), неверный порядок `BD 19` → `A1` | выставить speed 25/30 во время печати и 8/25 перед финальной подачей, не слать `BD < 4` ([meowprint §Energy and speed](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py)) |
| Изображение в зеркале/инвертировано | MSB-first вместо LSB-first или 1 = белый | reverse_bits и/или инверсия ([commander.py](https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py)) |
| Затемнение не меняется | два несовместимых отображения `A4`, big-endian `AF` | пробовать `0x31`–`0x35` и `01/03/05`, `AF` только little-endian ([meowprint §A4](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [classic-printers.md](https://raw.githubusercontent.com/Menturan/inkless-studio/main/docs/design/classic-printers.md)) |
| Принтер не виден после ядра 6.4 / Intel BT | прошивка Intel, BlueZ 5.66 | обновить прошивку/BlueZ; проверять discovery по UUID, не только по имени ([NaitLee#73](https://github.com/NaitLee/Cat-Printer/issues/73)) |
| «Communication failed» | принтер держит одно соединение | закрыть другие приложения ([Inkless Studio README](https://raw.githubusercontent.com/Menturan/inkless-studio/main/README.md)) |
| Пакеты «пропадают» | несколько кадров в одной записи или кадр через несколько записей | потоковый парсер с ресинхронизацией на `51 78` ([meowprint §Common frame](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)) |
| Низкая плотность при высоком токе / ресеты | просадка питания (brownout) на плотных заданиях | снизить energy, держать заряд, 1 из 4 сбоев correlates with low battery ([cataclysm research](https://raw.githubusercontent.com/s8n/cataclysm/main/docs/mx10-cat-printer-research.md)) |

Альтернативные стеки: Rust `the6p4c/catteprinter` на btleplug имеет сломанную поддержку Linux из-за отсутствия dbus property-change ([JJJollyjim hub](https://github.com/JJJollyjim/catprinter)); Go `piger/gattoprint` проверен на Debian 11/RPi4 ([gattoprint](https://github.com/piger/gattoprint)); C++ `CatGFX` для ESP32 требует ~5 мс задержек ([Adafruit guide](https://learn.adafruit.com/ble-cat-thermal-printer-with-memento.md?view=all)); CUPS/IPP-мост: `ipp://127.0.0.1:8095/` как Generic PostScript Printer + Netatalk/papd ([hamin.se blog](http://hamin.se/post/catPrinterWithAppleTalk)). На Raspberry Pi отсутствие надёжности Bleak/BlueZ отметил аддон Home Assistant ([dslytech/ha-timini-print-addon](https://github.com/dslytech/ha-timini-print-addon)).

---

## Где данные достоверны, а где — пробелы

**Высокая достоверность:**cadre-формат, CRC-8 и тестовые векторы, UUID `AE30/AE01/AE02`, raster 384/48 LSB-first, команды A0/A1/A2/A3/A4/A6/AF/BD/BE/BF, lattice-байты, точные байты pause/resume,_example статуса `A3` и `A8` — подтверждены несколькими независимыми реверсами и дампами ([meowprint protocol reference](https://docs.rs/meowprint/latest/meowprint/protocol/index.html), [bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info), [lisp3r capture](https://github.com/lisp3r/bluetooth-thermal-printer), [WerWolv blog](https://werwolv.net/posts/cat_printer/), [rbaron blog](https://rbaron.net/blog/2021/08/15/Reverse-engineering-the-cat-printer-bluetooth-protocol), [KapitanOczywisty](https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD)). Профили TiMini воспроизведены из вендорских приложений ([printer_profiles.json](https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_profiles.json)). MX10-особенности 2026 задокументированы на железе в cataclysm ([research doc](https://raw.githubusercontent.com/s8n/cataclysm/main/docs/mx10-cat-printer-research.md)).

**Средняя:** соответствие конкретной модели конкретной прошивке — в основном каталоги и таблицы драйверов без дампов ([OpenTLP GT01](https://opentlp.github.io/table-of-hardware/generic_gt01.html), [MX05](https://opentlp.github.io/table-of-hardware/generic_mx05.html), [MX06](https://opentlp.github.io/table-of-hardware/generic_mx06.html), [MX10](https://opentlp.github.io/table-of-hardware/generic_mx10.html)); advertised names MX05/MX06/MX10 выведены из номеров моделей, а не наблюдались ([gt_mx gaps](https://opentlp.github.io/table-of-hardware/generic_mx10.html)); сами UUID GT01/MX05/MX06/MX10 — каталожные, «unverified against hardware».

**Явные пробелы и конфликты:**

- Нет ни одного публичного packet capture, привязанного к устройству с advertised name MX05/MX06/MX10; все per-model утверждения — уровень каталога/таблиц ([gt_mx §Gaps Q3/Q5](https://opentlp.github.io/table-of-hardware/tiny.html)).
- Назначение `AE03`, `AE04`, `AE05`, `AE10` и второго сервиса `AE3A` на обычных устройствах неизвестно; связь `AF30` с конкретной прошивкой не установлена ([ble_protocol gaps](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)).
- Полные схемы ответов `A3`/`A9` и `A8` Beyond observed examples отсутствуют; форматы `BA`, `BB`, `B2`, `B3` не описаны ([ble_protocol gaps](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)).
- Байты 1–2 ответа `A3` (возможно батарея/температура) не расшифрованы; числового уровня заряда и температуры для common-семьи нет ([bitbank2 wiki](https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info), [print_format gaps](https://github.com/dasistdaniel/CatPrinter/blob/main/docs/PROTOCOL.md)).
- Надёжного completion-сигнала для common-семьи нет; нулевой `AE` неоднозначен ([meowprint §Delivery](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)).
- Нет teardown/BOM MX05/MX06/MX10; ёмкость батарей, размеры, диаметр рулона, скорость печати, разъёмы не подтверждены ([gt_mx §Gaps Q1](https://github.com/JJJollyjim/catprinter)).
- Смысл `0x12` и覆盖范围 его наличия во всех прошивках GB03 не документирован ([gb_series gaps](https://github.com/WerWolv/PythonCatPrinter/issues/4)); прошивочные регрессии подтверждены только для MX-вариантов ([cataclysm research](https://raw.githubusercontent.com/s8n/cataclysm/main/docs/mx10-cat-printer-research.md)).
- Нет FCC/CE-подач и даташитов для GB01/GT01/MX05/MX06/MX10 как термопринтеров; OEM/ODM-идентичность не установлена ([opentlp tiny](https://opentlp.github.io/table-of-hardware/tiny.html), [gb_series gaps](https://github.com/WerWolv/PythonCatPrinter/issues/4)).
- Противоречие по битовому порядку: kitty-printer (reverse bits, LSB-first) против aoscarius PROTOCOL.md (MSB-first) — оба дают рабочую печать на разных линейках, вероятно разница в представлении PBM vs canvas ([software_ecosystem gaps](https://raw.githubusercontent.com/aoscarius/meowprinter/master/PROTOCOL.md)).
- Противоречие по команде `AE` vs `A3` в кадрах pause/resume: kitty-printer использует `A3`, остальные — `AE` ([cat-protocol.ts](https://raw.githubusercontent.com/NaitLee/kitty-printer/main/common/cat-protocol.ts), [meowprint](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)).
- Противоречие по MX05: OpenTLP WalkPrint включает MX05 в V5X-семейство, тогда как каталог Tiny относит его к `51 78` ([WalkPrint](https://opentlp.github.io/table-of-hardware/walkprint.html), [MX05](https://opentlp.github.io/table-of-hardware/generic_mx05.html)).
- Нет измеренных значений ATT MTU для этих принтеров — только выбранные драйверами размеры записи ([gt_mx gaps](https://opentlp.github.io/table-of-hardware/tiny.html)); нет Buffered size / максимума строк на задание ([ble_protocol gaps](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)); не описано поведение flow-control на прошивках, не шлющих `AE` ([ble_protocol gaps](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)).
- Алгоритм бинаризации iPrint, внутренний смысл полезной нагрузки A6, точный LZO-вариант и группировка V5G, отображение `A4` — не установлены ([print_format gaps](https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/img.py), [meowprint §LZO](https://docs.rs/meowprint/latest/meowprint/protocol/index.html)).
- Точные текущие звёзды репозиториев и лицензии некоторых репо (`xome4ok`, `JJJollyjim/PyCatte`, `zmras`, `coreinnovations`) — аппроксимации агрегаторов или «см. репо» ([software_ecosystem gaps](https://relatedrepos.com/gh/rbaron/catprinter)).
- Китайские источники (Gitee/CSDN/WeChat) и страницы Google Play/App Store не были доступны через инструменты поиска ([gb_series gaps](https://github.com/WerWolv/PythonCatPrinter/issues/4), [software_ecosystem §Q1 gaps](https://gitee.com/bigmanLau/wx_ble_print_express)).

---

## Conclusion

Практический вывод: «протокол Cat Printer» — это не спецификация вендора, а устойчивый де-факто стандарт, четыре опорных элемента которого (кадр `51 78` с CRC-8 по payload, GATT `AE30/AE01/AE02`, растр 384/48 LSB-first и команды A0–BF) воспроизведены в десятках реализаций и потому надёжны; всё остальное — подозрительно похожие, но variant-specific детали, которые следует выносить в таблицу профилей, а не в код. Второй вывод: главный риск для Linux-драйвера — не столько сами байты, сколько идентификация железа и тайминги: имя устройства врёт, `A1` на MX не работает, а отсутствие ACK превращает «печать завершена» в эвристику. Поэтому архитектура должна быть data-driven (профиль на модель + probing), с потоковым парсером кадра, уважением `AE`-пауз, чанками ≤100–120 Б и 4–20 мс, и явным разделением для MXW01/V5X и RFCOMM-YHK — попытка завести их общим драйвером `51 78` обречена. Наконец, пласт 2026 года (cataclysm, TiMini, purrint) показывает, что протокол продолжает уточняться прямо на железе: кадр `0xBC` и просадки питания на MX10 — это уже не «историческая справка», а актуальные базовые требования к любой новой реализации.
## Полный перечень источников (все URL из исходных заметок)

Ниже приведены все ссылки, встречающиеся в пяти research_NOTES-файлах, включая те, что дублируют citing в тексте отчёта в слегка иной форме (branch main/master, trailing slash).

- http://hamin.se/post/catPrinterWithAppleTalk
- https://api.github.com/repos/Dejniel/TiMini-Print
- https://api.github.com/repos/WerWolv/PythonCatPrinter
- https://api.github.com/repos/loky98/printer-cat
- https://api.github.com/repos/zmras/cat-printer-web
- https://apt.izzysoft.de/fdroid/index/apk/io.github.naitlee.catprinter
- https://community.home-assistant.io/t/cat-printer-custom-integration/1025545
- https://deepwiki.com/NaitLee/Cat-Printer/1.2-supported-hardware
- https://deepwiki.com/NaitLee/Cat-Printer/4-features
- https://deepwiki.com/opuu/cat-printer
- https://deepwiki.com/opuu/cat-printer/1-overview
- https://deepwiki.com/opuu/cat-printer/2-getting-started
- https://docs.rs/meowprint/latest/meowprint/protocol/index.html
- https://fccid.io/2BCBZ-X1
- https://fccid.io/m/19320b3e378fa563bc9123eb157fc52bcd2e01d4813db13705689f4036073208.pdf
- https://gitee.com/7351/wx_ble_print_express
- https://gitee.com/bigmanLau/wx_ble_print_express
- https://github.com/Caeden01/wb-library-poem-collector-printer-drivers
- https://github.com/DL6ER/labelburg/pull/336
- https://github.com/Dejniel/TiMini-Print
- https://github.com/JJJollyjim/catprinter
- https://github.com/KapitanOczywisty/Cat-Printer-Protocol/blob/main/README.MD
- https://github.com/MaikelChan/CatPrinterBLE
- https://github.com/MaikelChan/CatPrinterBLE/
- https://github.com/Mywk/iPrintUtility
- https://github.com/NaitLee/Cat-Printer
- https://github.com/NaitLee/Cat-Printer/blob/master/README.md
- https://github.com/NaitLee/Cat-Printer/discussions/79
- https://github.com/NaitLee/Cat-Printer/issues
- https://github.com/NaitLee/Cat-Printer/issues/10
- https://github.com/NaitLee/Cat-Printer/issues/107
- https://github.com/NaitLee/Cat-Printer/issues/42
- https://github.com/NaitLee/Cat-Printer/issues/73
- https://github.com/NaitLee/kitty-printer
- https://github.com/NielsLeenheer/WebBluetoothReceiptPrinter
- https://github.com/TheNitek/CatGFX
- https://github.com/WerWolv/PythonCatPrinter
- https://github.com/WerWolv/PythonCatPrinter/issues/2
- https://github.com/WerWolv/PythonCatPrinter/issues/3
- https://github.com/WerWolv/PythonCatPrinter/issues/4
- https://github.com/aayaffe/ThermalPrinterBLE
- https://github.com/abhigkar/YHK-Cat-Thermal-Printer
- https://github.com/amber-sixel/gb01print
- https://github.com/aoscarius/meowprinter
- https://github.com/at-point-of-sale/MeowPrinterEncoder
- https://github.com/at-point-of-sale/WebBluetoothReceiptPrinter
- https://github.com/bitbank2/Thermal_Printer
- https://github.com/bitbank2/Thermal_Printer/blob/master/src/Thermal_Printer.cpp
- https://github.com/bitbank2/Thermal_Printer/issues/12
- https://github.com/bitbank2/Thermal_Printer/wiki/Cat-Rabbit-printer-info
- https://github.com/cicloid/printable
- https://github.com/cicloid/printable/blob/main/docs/PROTOCOL.md
- https://github.com/dasistdaniel/CatPrinter/blob/main/docs/PROTOCOL.md
- https://github.com/dropalltables/catprinter/blob/main/PROTOCOL.md
- https://github.com/dslytech/ha-timini-print-addon
- https://github.com/elyez-dev/MeowPrinter
- https://github.com/francisrath/pdb-print/pull/22
- https://github.com/fulda1/Thermal_Printer/wiki/Cat-printer-protocol
- https://github.com/fun6400/cat-printer
- https://github.com/howard/home-assistant-catprinter
- https://github.com/jeffrafter/phomemo
- https://github.com/jeremy46231/MXW01-catprinter/blob/0744587459fbe9644b4a2295c9a3ecb06b12d5cc/PROTOCOL.md
- https://github.com/jjjollyjim/catprinter
- https://github.com/lisp3r/bluetooth-thermal-printer
- https://github.com/mazoqui/thermy
- https://github.com/moeux/cat-printer
- https://github.com/opuu/cat-printer
- https://github.com/piger/gattoprint
- https://github.com/rbaron/catprinter
- https://github.com/rbaron/catprinter/
- https://github.com/rbaron/catprinter/issues/2
- https://github.com/rbaron/catprinter/issues/36
- https://github.com/rbaron/catprinter/issues/7
- https://github.com/renzenicolai/catprinter-test/blob/main/main/main.c
- https://github.com/rhnvrm/catprinter/blob/master/docs/pd01-protocol.md
- https://github.com/s8n/cataclysm
- https://github.com/taylorcoffelt/hass-coreinnovations
- https://github.com/the6p4c/catteprinter
- https://github.com/thiagokokada/MeowPrinter
- https://github.com/xome4ok/cat-printer
- https://github.com/zmras/cat-printer-web
- https://github.com/zmras/cat-printer-web/blob/main/docs/adr/0006-hardware-validation-over-docs.md
- https://learn.adafruit.com/ble-cat-thermal-printer-with-memento.md?view=all
- https://learn.adafruit.com/ble-thermal-cat-printer-with-circuitpython/installing-the-code
- https://manuals.plus/m/28eab1b204dcd91354cd2c83442615315aedeee4de458affb22ebb7260f1e373
- https://opentlp.github.io/table-of-hardware/catprinter-v5x.html
- https://opentlp.github.io/table-of-hardware/generic_gt01.html
- https://opentlp.github.io/table-of-hardware/generic_mx05.html
- https://opentlp.github.io/table-of-hardware/generic_mx06.html
- https://opentlp.github.io/table-of-hardware/generic_mx10.html
- https://opentlp.github.io/table-of-hardware/index.html
- https://opentlp.github.io/table-of-hardware/iprint.html
- https://opentlp.github.io/table-of-hardware/niimbot.html
- https://opentlp.github.io/table-of-hardware/phomemo.html
- https://opentlp.github.io/table-of-hardware/print-master.html
- https://opentlp.github.io/table-of-hardware/tiny-print.html
- https://opentlp.github.io/table-of-hardware/tiny.html
- https://opentlp.github.io/table-of-hardware/walkprint.html
- https://opuu.github.io/cat-printer
- https://opuu.github.io/cat-printer/
- https://pacochan.net/software/cat-printer-ble/
- https://printers.niim.blue/interfacing/proto/
- https://pub.dev/packages/flutter_thermal_printer
- https://pub.dev/packages/thermal_printer_flutter
- https://pypi.org/project/bleprinter
- https://pypi.org/project/purrint
- https://pypi.org/project/purrint/
- https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/README.md
- https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/docs/catalog.md
- https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/docs/protocol.md
- https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/origins.json
- https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_models.json
- https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_paper_presets.json
- https://raw.githubusercontent.com/Dejniel/TiMini-Print/master/timiniprint/data/printer_profiles.json
- https://raw.githubusercontent.com/Menturan/inkless-studio/main/README.md
- https://raw.githubusercontent.com/Menturan/inkless-studio/main/docs/design/classic-printers.md
- https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/README.md
- https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer.py
- https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/commander.py
- https://raw.githubusercontent.com/NaitLee/Cat-Printer/main/printer_lib/models.py
- https://raw.githubusercontent.com/NaitLee/Cat-Printer/master/printer_lib/commander.py
- https://raw.githubusercontent.com/NaitLee/kitty-printer/main/common/cat-protocol.ts
- https://raw.githubusercontent.com/RobertoMatarrese/ProxyPrinterService/main/README.md
- https://raw.githubusercontent.com/TheNitek/CatGFX/master/src/CatGFX.cpp
- https://raw.githubusercontent.com/WerWolv/PythonCatPrinter/master/README.md
- https://raw.githubusercontent.com/WerWolv/PythonCatPrinter/master/cat_printer.py
- https://raw.githubusercontent.com/aoscarius/meowprinter/master/PROTOCOL.md
- https://raw.githubusercontent.com/cihanyakar/catprint/main/README.md
- https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/cmds.py
- https://raw.githubusercontent.com/rbaron/catprinter/main/catprinter/img.py
- https://raw.githubusercontent.com/s8n/cataclysm/main/docs/mx10-cat-printer-research.md
- https://rbaron.net/blog/2021/08/15/Reverse-engineering-the-cat-printer-bluetooth-protocol
- https://relatedrepos.com/gh/JJJollyjim/catprinter
- https://relatedrepos.com/gh/NaitLee/Cat-Printer
- https://relatedrepos.com/gh/rbaron/catprinter
- https://relatedrepos.com/gh/the6p4c/catteprinter
- https://socket.dev/npm/package/@point-of-sale/meow-printer-encoder
- https://tildeforge.dev/gigog27/thermal-printer/src/branch/main/ARTICLE.md
- https://werwolv.net/posts/cat_printer/
- https://www.hackster.io/abhinav-golwalkar/yhk-cat-thermal-printer-f2b01a
- https://www.scribd.com/document/988766728/TTSP-COMPANY-PROFILE
