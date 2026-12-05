# Живая проверка: YHK-E19A (WalkPrint)

Дата: 2026-12-05. Проверено на реальном устройстве.

## Идентификация

- Advertised name: `YHK-E19A`; MAC `26:00:01:01:E1:9A`
  (BlueZ показывает `AddressType: public`; в LE Advertising Report — type `0x01`, random).
- EIR (Classic) содержит: Class `0x10091c`, manufacturer id `29282` (не назначен),
  payload `32 32 78 78 11 22 33 44 55 66 aa bb 00 00` (`"22xx" …`).
- Ответы принтера (RFCOMM ch2, ESC/POS):
  - `1E 47 03` → `HV=H1.0,SV=V1.01,VOLT=8200mv,DPI=384,\x00`
  - `1D 67 39` → `sn:CCHW26000101E19A.\x00`
  - `1D 67 69` → `public id:0212.\x00`

## Транспорты

1. **Classic SPP / RFCOMM channel 2** — рабочий и предпочтительный путь.
   Python: `socket(AF_BLUETOOTH, SOCK_STREAM, BTPROTO_RFCOMM)`; root не требуется.
2. **BLE GATT** — Microchip/ISSC Transparent UART:
   - service `49535343-fe7d-4ae5-8fa9-9fafd205e455`
   - write `…-8841-…` (h=0x000b), write `…-6daa-…` (h=0x0009)
   - notify `…-1e4d-…` (h=0x0006), notify/write `…-aca3-…` (h=0x000d)
   - те же ESC/POS-байты; проверено `gatttool` после остановки `bluetoothd`.

## Протокол (ESC/POS subset, не 51 78)

| Назначение | Байты |
|---|---|
| Init | `1B 40` |
| Status | `1E 47 03` |
| Serial | `1D 67 39` |
| Product | `1D 67 69` |
| Start job | `1D 49 F0 19` |
| Raster | `1D 76 30 00 xL xH yL yH data` |
| Feed | `0A` × N |

Растр: 384 px, 48 байт/строка, MSB-first, 1 = чёрный. Перед отправкой
изображение поворачивается на 180° и инвертируется (PIL `1 = white`).

## Подводные камни

- BlueZ `connect` падает с `BREDR.ProfileUnavailable`, т.к. видит и SPP `0x1101`,
  и LE-сервис; для RFCOMM это не важно, канал открывается напрямую.
- Принтер держит одно соединение: повторное подключение сразу после закрытия
  даёт `EBUSY` (errno 16); нужен ретрай через ~1.5 с.
- `gatttool` требует `-t public` (по `-t random` не подключается), а `bluetoothd`
  лучше остановить, иначе он перехватывает/рвёт LE-линк.
- `l2ping`/`sdptool browse` по Classic не отвечают, хотя RFCOMM ch2 работает.

## Реализация

`catprinter.py` в корне проекта: `scan`, `info`, `status`, `print`, `feed`, `raw`.
Печать проверена командой:

```bash
printf 'Cat Printer OK\nYHK-E19A  DPI 384' | ./catprinter.py print --font-size 18 --feed 3
```
