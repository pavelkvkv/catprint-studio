# Архитектура CatPrint Studio

Документ фиксирует принятые решения, места, где реализация уточняет ТЗ, и
контракты между подсистемами. ТЗ: `docs/ТЗ_CatPrint_Studio.md`.

## 1. Крейты и зависимости

```
catprint-studio (bin, app/)
 ├── cprint-doc      модель, undo, .cprint
 ├── cprint-config   профили устройств/бумаги, батарея, XDG
 ├── cprint-render   конвейер, эффекты, дизеринги, текст, упаковка
 └── cprint-printer  ESC/POS, RFCOMM, менеджер заданий
```

- `cprint-render` зависит только от `cprint-doc` (типы сцены) и не знает про
  egui/транспорт. Параметры печати передаются `RenderParams` (ширина головки,
  offset/ширина бумаги, высота, DPI), поэтому рендер не зависит и от config.
- `cprint-printer` не зависит от UI и рендера; единственный вход — `PackedRaster`.
- `cprint-config` — чистые данные + файлы; ни UI, ни транспорта.
- `app` — единственное место, где встречаются все четыре и egui.

## 2. Конвейер рендера

`Renderer::render(&Document, &RenderParams) -> RenderOutput`:

1. Логический буфер шириной `head_width_dots`, белый; контент кладётся начиная
   с `paper_offset_dots`. Параллельно строится grayscale-буфер paper area
   (`paper_width_dots × height_dots`) для режима «Оригинал».
2. Объекты в z-порядке:
   - **Image**: декодирование (кэш по `AssetId`) → crop → `EffectStack`
     (brightness → contrast → gamma → invert) → resize (area вниз / bilinear
     вверх) → поворот/флип инверсной трансформацией → квантование
     `QuantSettings` объекта → запись 1-битного слоя. Изображение непрозрачное:
     нули стирают нижние слои. В grayscale-буфет пишется значение до квантования.
   - **PixToPix**: 1 px = 1 точка, целый масштаб, nearest, целые координаты.
   - **Text**: `TextObject.height_dots` — размер em в точках; line advance =
     `height_dots × line_spacing`; перенос по `block_width_dots`; выравнивание.
     Глифы композитятся с альфой (`alpha = 255 − gray`) в grayscale, а в
     1-битный слой попадают только чернила (`gray < 128`, всегда порог).
   - **Shape**: rect/frame/line со `stroke_dots`, поворот как у изображений.
3. **Маска бумаги — инвариант**: все биты логического буфера вне
   `[paper_offset, paper_offset + paper_width)` обнуляются в упаковщике
   (`pack::mask_bits`). Объект не может обойти маску.
4. **Упаковка**: строка `r` печатного растра = реверс битов строки
   `height−1−r` логического буфера; MSB-first, 1 = чернила; ширина —
   `ceil(head_width/8)` байт. Это ровно то, что делает `catprinter.py`
   (`rotate(180)` + инверсия PIL), и то, что ожидает `GS v 0`.

### Уточнение к §5 ТЗ

Диаграмма ТЗ показывает «композит → глобальное квантование», но модель
объекта (§4.2) хранит `QuantSettings` на изображение, а §2.6 требует настройку
дизеринга для выбранного изображения. Реализовано **квантование на объект**:
каждый Image квантуется своими настройками при композитинге, текст/фигуры
порогуются, затем маска и упаковка. «Оригинал» — grayscale-композит до
квантования. Это сохраняет per-object UX и WYSIWYG; кросс-объектные эффекты
дизеринга (ошибка, перетекающая через границу объекта) сознательно не
переносятся.

### Текст и геометрия

`transform.w/h` текста — производные от растеризации, а не источник размера:
после изменения содержимого/гарнитуры/высоты `App::sync_text_bounds` вызывает
`FontBook::rasterize` и обновляет bounding box. Resize мышью:
- углы — масштабируют `height_dots` и (если задана) `block_width_dots`
  пропорционально;
- N/S — только `height_dots`;
- E/W — только `block_width_dots` (глифы не растягиваются);
- минимум `editor.min_text_height_dots` проверяется в resize-команде и
  останавливает уменьшение с подсветкой ручки (ручной ввод ниже минимума
  разрешён с предупреждением).

### Шрифты

`FontBook` (cprint-render) грузит встроенные DejaVu Sans / DejaVu Sans Mono
(`include_bytes!`) и системные через `fontdb`; отсутствующая гарнитура даёт
`RenderWarning::FontMissing` и fallback. GUI-превью гарнитур (`fonts.rs`)
лениво добавляет системные шрифты в egui (`FontInsert`), не более 40 в списке
за раз — чтобы не грузить все CJK-файлы сразу.

## 3. Модель и undo

- Координаты — f32 в точках печати; DPI — из активного профиля.
- Ассеты immutable, хранятся один раз (`BTreeMap<AssetId, ImageAsset>`),
  данные в `Arc<Vec<u8>>`; объекты ссылаются по id.
- Undo (`EditorHistory`): снимки `Document`. Ассеты за `Arc`, поэтому снимок
  дёшев; поведение — command-pattern по смыслу (до/после), лимит 200,
  `CoalesceKey` + окно 300 мс склеивают drag/resize/слайдеры. Новая мутация
  очищает redo.
- `.cprint` — ZIP: `project.json` + `assets/<id>-<name>`; запись через
  `<file>.tmp<pid>` + `rename`; повреждённый/будущий формат — понятная ошибка.

## 4. Фоновый рендер и предпросмотр

- `RenderWorker` — отдельный поток, владеет `Renderer`; запросы
  `{generation, doc, params}`, при занятости очередь схлопывается до последнего.
- UI дебаунсит 100 мс и шлёт generation; устаревшие ответы отбрасываются.
- На каждый результат строятся две текстуры: Original (grayscale) и Print
  (1-битный). Печатная текстура **разворачивается обратно на 180°** для
  WYSIWYG-показа (в растре она хранится в принтерном порядке).
- Очень высокие холсты (до 40 000 строк) даунсемплятся целым шагом под лимит
  GPU-текстуры; печать всегда использует полноразмерный `PackedRaster`.

## 5. Холст/UX (app)

- Один immediate-mode виджет: ruler-полосы, paper strip, printable area,
  текстура, сетка точек (авто при Print + zoom ≥ 400 %), рамки/ручки,
  snap-линии.
- Машина состояний `CanvasDrag`: Move / Resize / Rotate / Pan / CanvasHeight /
  Marquee. Undo-запись — один раз на `drag_stopped`.
- Привязки: края/центры холста и невыделенных объектов; порог 6 px; Alt
  отключает. Поворот с Shift — шаг 15°.
- Resize с учётом поворота: дельта переводится в локальные оси, неподвижный
  якорь (противоположный угол/край) сохраняется, центр пересчитывается.
- Tab/P — режим; Ctrl+колесо/+/− — зум вокруг курсора; Ctrl+0/1 — вписать/100 %;
  Space+ЛКМ/СКМ — панорама; нижний край — высота холста.

## 6. Транспорт и задания

- `Transport` — трейт (connect/write/read_timeout/disconnect); продакшн —
  `RfcommTransport` на `libc` `AF_BLUETOOTH/SOCK_STREAM/BTPROTO_RFCOMM`,
  retry EBUSY/EAGAIN 8×1.5 с, SO_RCVTIMEO/SO_SNDTIMEO, Drop закрывает сокет.
- `PrinterService::spawn(factory)` — рабочий поток; `factory(mac, channel)`
  создаёт транспорт под конкретное подключение (так mock-тесты и реальный
  RFCOMM используют один код).
- Команды: Connect/Disconnect/QueryStatus/QuerySerial/QueryProduct/
  QueryTemperature/Print/Feed/Shutdown. События: State/Status/Serial/Product/
  Progress/JobFinished/Temperature/Error/Info.
- Задание: `validate_raster` (height>0, ширина = профиль, непустой, размер
  данных) → density → init → raster header+data → feed; чанки и паузы из
  профиля; прогресс каждые 8 чанков; отмена между чанками (feed 2 строки,
  disconnect); ошибка записи = `Failed`, без авто-reconnect (лента
  односторонняя).
- Сканирование — `bluetoothctl --timeout N scan on` в фоновом потоке,
  ANSI-очистка, дедуп по MAC; матчинг профилей по приоритету MAC > имя >
  public id > SV.

## 7. Профили, батарея, конфиг

- `DeviceProfile`: match rules, transport (канал/чанки/паузы/таймауты), head
  (DPI/ширина), battery (cells, volt_scale, кривая, пороги), caps, бумага.
- Встроенные `yhk-e19a` (проверенный, caps verified) и `generic-yhk` (шаблон,
  caps «не проверено»); пользовательские override-ят встроенные по id.
- Батарея: `V_cell = VOLT_raw × volt_scale / cells`, SoC — линейная
  интерполяция табличной кривой 1S; UI всегда пишет «оценка» и показывает raw →
  скорректированное. Во время задания SoC не опрашивается.
- XDG: config.toml / device_profiles.toml / paper_profiles.toml; state.json
  (окно, недавние, последний MAC), autosave.cprint, лог.

## 8. Тестовая стратегия

- `cprint-doc`: ZIP round-trip, атомарность, миграция, undo/coalescing/лимит.
- `cprint-config`: приоритеты матчинга, регистронезависимость, 1S/2S батарея,
  пороги, фильтрация бумаги, TOML round-trip, XDG.
- `cprint-render`: golden-дизеринги, resize, эффекты, текст (непустые
  чернила/перенос/выравнивание), упаковка и property-тест маски (все биты вне
  области = 0), рендер документа с фигурой/текстом.
- `cprint-printer`: golden-байты команд, парсеры реальных ответов, валидатор,
  build_job, mock-транспорт (успех/отмена/обрыв/EBUSY/таймаут), GrayEncoder.
- `app`: геометрия resize (якорь, минимум текста, боковые ручки), hit-test
  поворота, конвертация растра.

Ограничение: GUI и RFCOMM не запускаются в CI; приёмка на железе — по
`docs/REQUIREMENTS_TRACE.md`.
