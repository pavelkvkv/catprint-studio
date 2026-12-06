---
name: gui-smoke
description: "Собрать CatPrint Studio и визуально проверить интерфейс в изолированном Xvfb — скриншот окна, первый рендер, отсутствие panic; не трогает Wayland-сессию пользователя и принтер."
disable-model-invocation: true
allowed-tools: Bash, Read
---

# /gui-smoke — визуальный smoke GUI в Xvfb

Запускает release-бинарь в отдельном Xvfb с временными `XDG_CONFIG_HOME`/`XDG_STATE_HOME`, снимает скриншот окна и проверяет лог. **Не подключается к принтеру.**

## Запуск

```bash
.claude/skills/gui-smoke/scripts/run.sh
# или с путями:
.claude/skills/gui-smoke/scripts/run.sh /tmp/catprint-gui.png /tmp/catprint-gui.log
```

Скрипт:
- собирает `cargo build --release`;
- поднимает Xvfb на свободном дисплее (`CATPRINT_DISPLAY`, по умолчанию 101);
- использует `WAYLAND_DISPLAY=` и `DISPLAY=:N`, lavapipe/vulkan;
- ждёт окно через `xdotool search --name "CatPrint Studio"`;
- снимает окно через `import -window`;
- проверяет в логе `первый кадр предпросмотра отрендерен` и отсутствие `panic`;
- всегда убирает процессы и временные каталоги.

Требуются `Xvfb`, `xdotool`, ImageMagick (`import`), Vulkan lavapipe. Скрипт сам сообщит, чего не хватает.

## После запуска

1. Прочитать PNG через Read и описать, что видно: панели, вкладки, холст, статус.
2. Если нужен интерактивный сценарий, добавить `xdotool`-команды **внутри того же Xvfb** (скрипт печатает `DISPLAY` в логе; удобнее временно скопировать сценарий из `scripts/run.sh` в `/tmp` и расширить его).
3. Проверить, что в логе нет `panic`, `ERROR` от рендера и что окно отвечает на клики.

## Ограничения

- Не использовать `DISPLAY=:0` и не запускать окно на рабочем столе пользователя.
- Не подключать принтер и не печатать.
- Временные `XDG_*` обязательны, иначе тест может создать автосохранение в реальном state-каталоге.
