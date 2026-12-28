# Гайд по диагностике и починке сискана и хуков Phencord после обновлений Discord Phoenix

Этот гайд описывает рабочий процесс восстановления `phencord check` и нативных хуков (`phencord-sigscan`, `phencord-loader`, `plugins/*`) после обновлений Discord Phoenix под **macOS (Arm64 Mach-O)** и **Windows (x64 PE)**.

---

## 0. Откуда узнать, что вышла новая сборка

Workflow [`discord-watch.yml`](../.github/workflows/discord-watch.yml) каждые три часа спрашивает у Discord свежую сборку Stable. Если она новее закреплённых в [`.github/phoenix-pins.json`](../.github/phoenix-pins.json), он сканирует её под все системы и ведёт в репозитории одну задачу с меткой `discord-update`. В ней сломанные плагины, пропавшие места сканера и функции macOS arm64, у которых изменились параметры. Последнее сканер сам не видит, адрес найден верно, а Discord падает уже во время работы.

То же самое на закреплённых сборках проверяет задача `phoenix-sigscan-check` в каждом PR. Она падает, если плагин из [`docs/PLUGINS.md`](PLUGINS.md) перестал работать там, где он обещан.

После починки закрепите новую сборку, поднимите `phoenix_version` в `Cargo.toml` и выпустите версию. Пока этого нет, Phencord никому новую сборку не предлагает, а старая перестаёт запускаться через 14 дней после того, как Discord её собрал.

```bash
cargo build --release -p phencord-launcher
python3 -B scripts/phoenix_pins.py update --phencord target/release/phencord
```

---

## 1. Первичная диагностика

### Шаг 1. Запустите чекер

На **macOS**:

```bash
cargo build --release --bin phencord
./target/release/phencord check
# или конкретный бинарник
./target/release/phencord check --app "/Applications/Discord Phoenix.app/Contents/MacOS/Discord"
```

На **Windows (PowerShell)**:

```powershell
cargo build --release --bin phencord
.\target\release\phencord.exe check
# проверка обратной совместимости на предыдущей сборке Discord
.\target\release\phencord.exe check --app "$env:LOCALAPPDATA\Discord\phoenix-2.0.101321\Discord.exe"
```

Для чтения всех полей (в том числе тех, что не выводятся в короткую сводку, вроде `tray_unread_patch`, `stream_t1_off`, `json_str_to_value_indirect`) используйте `--json`.

### Шаг 2. Отделите критические поломки от допустимых пропусков

1. Любой `[FAIL]` (например, `access_gate`, `gpui`, `actions`, `fake_nitro`, `settings`) требует обязательного разбора.
2. `[WARN]` в `fake_nitro` (неполный счётчик `N/17`) означает, что часть хуков не нашлась или сработал каскадный отказ.
3. Поля `None`, `[]` или `[SKIP]`, которые являются нормой после инлайна или замены механизма в новых версиях (`2.0.101686`).
   - `settings.guards=[]` при наличии `page_vis=Some(...)` - вместо патча диапазонов страниц работает хук `is_page_visible`.
   - `settings.push=None` при наличии `grow=Some(...)` и `entries=Some(...)` - `Vec::push` заинлайнен, вставка идёт через `sidebar_render_entries` + `RawVec::grow_one`.
   - `overlay.vec_push=None` при наличии `grow=Some(...)` - элемент добавляется напрямую через `RawVec<AnyElement>::grow_one`.
   - `wave2_ui.mosaic.single=None` и `msg_gates.upload_slot.str=None` - мелкие функции заинлайнены в вызывающих методах, доступность (`ScanAvailability`) опирается на альтернативные сигнатуры.
   - `actions.rest.options_default_rva=[SKIP] inlined` - штатная инициализация без отдельной функции.

> [!IMPORTANT]
> После любого добавления или изменения полей в структурах `*Sigs` обязательно увеличивайте `SCAN_SCHEMA_VERSION` в [`crates/phencord-sigscan/src/locate/mod.rs`](../crates/phencord-sigscan/src/locate/mod.rs), иначе лаунчер продолжит читать устаревший кэш сканирования с диска.

---

## 2. Где что лежит в коде

| Что чиним | Сканер (`phencord-sigscan`) | Рантайм (`phencord-loader` / `plugins/`) |
|---|---|---|
| Общая оркестрация и кэш-версия | `src/locate/batch.rs`, `src/locate/mod.rs`, `src/locate/core.rs` | `src/bootstrap.rs` |
| `access_gate`, `mana_theme`, `gateway` | `src/locate/core.rs`, `src/locate/mod.rs` | `src/boot_gate.rs`, `src/theme_hook/` |
| `settings` (`page_vis`, `sidebar`, `overlay`, `setter`, `win_dirty`) | `src/locate_settings/` | `src/settings/{install.rs, detours.rs, splice.rs, visibility.rs}` |
| `gpui` и `ui_tap` (виджеты, `StyleRefinement`, события) | `src/locate_gpui/` | `src/gpui/`, `src/ui_tap/` |
| `fake_nitro` (`17` хуков Nitro, GoLive, эмодзи, стикеров, JSON) | `src/locate_fakenitro/{mod.rs, premium.rs, messages.rs, stickers.rs}` | `plugins/fakenitro/{hooks.rs, verdict.rs, state.rs}`, `src/plugin_bus/{install.rs, messages.rs}` |
| `plugin_hooks`, `wave2_ui`, `composer`, `msg_gates`, `taskbar_badge` | `src/locate_plugins/` | `src/plugin_bus/` |
| `actions` (GPUI `App`, `Window`, REST, `Store`, `Ops`) | `src/locate_actions/` | `src/actions/` |
| `menus` (контекстные меню и поиск) | `src/locate_menus/` | `src/menus/` |

Вся тяжёлая линейная работа по поиску ссылок на строки и константы сосредоточена в одном проходе `locate_all` в [`crates/phencord-sigscan/src/locate/batch.rs`](../crates/phencord-sigscan/src/locate/batch.rs). Сначала собираются наборы целевых адресов (`rodata_set`, слоты `&str`, таблицы локаций `.rs`), затем вызывается один общий `find_code_refs(img, &all_targets)`, и уже из найденных функций строятся графы вызовов (`func_decode::find_callers`, `func_decode::func_calls`).

Сам код и данные `locate_all` обходит один раз, в начале. Временный индекс из [`crates/phencord-sigscan/src/index/`](../crates/phencord-sigscan/src/index/mod.rs) запоминает все вызовы, ссылки, указатели и `core::panic::Location`, а `find_callers`, `find_code_refs`, `index::data_pointers` и остальные поиски отвечают из него. Окно Discord не появляется, пока поиск не закончен, поэтому новый локатор спрашивает индекс, а не обходит `img.text` или `img.data` ещё раз.

---

## 3. Инструменты разбора бинарников

### macOS (Arm64 Mach-O)

База образа в IDA/LLDB - `0x100000000` (`VA = 0x100000000 + RVA`). Не используйте `objdump --macho -d` без границ на всём бинарнике (`235 MiB`), так как это займёт минуты. Быстрее всего работать через `lldb -b` без загрузки зависимостей и короткие Python-скрипты.

1. Дизассемблирование конкретной функции или RVA за ~1 с.

```bash
lldb -b \
  -o "target create --no-dependents -a arm64 '/Applications/Discord Phoenix.app/Contents/MacOS/Discord'" \
  -o "disassemble -s 0x10dac2000 -c 60"
```

2. Быстрый поиск инструкций, вызовов `bl`/`b` или сдвинутых смещений в `__TEXT,__text` через Python `memoryview`.

```python
import struct

path = "/Applications/Discord Phoenix.app/Contents/MacOS/Discord"
with open(path, "rb") as f:
    hdr = f.read(4096)
    ncmds = struct.unpack_from("<I", hdr, 16)[0]
    off, foff, fsz = 32, 0, 0
    for _ in range(ncmds):
        cmd, cmdsize = struct.unpack_from("<II", hdr, off)
        if cmd == 0x19 and hdr[off + 8 : off + 24].split(b"\0", 1)[0] == b"__TEXT":
            _, _, foff, fsz = struct.unpack_from("<QQQQ", hdr, off + 24)
            break
        off += cmdsize
    f.seek(foff)
    text = f.read(fsz)

mv = memoryview(text).cast("I")
# Пример поиска всех bl на заданный RVA
target_rva = 0x2d1a90
for i, w in enumerate(mv):
    if (w & 0xfc000000) in (0x94000000, 0x14000000):
        imm26 = (w & 0x03ffffff) - (0x04000000 if (w & 0x02000000) else 0)
        if i * 4 + imm26 * 4 == target_rva:
            print(f"caller RVA = {i * 4:#x}")
```

3. Особенности Arm64 ABI и LLVM outlining в Discord Phoenix.
   - Косвенный возврат (`sret`) передаётся через регистр `x8`, а `InlineHook::attach_sret` / `sret_caller` транслирует его в первый аргумент Rust (`a0`) для унификации с x64.
   - LLVM часто выносит мелкие хвостовые переходы в отдельные branch-таблицы (`b 0x...`). В `phencord-sigscan` для их разворачивания используются `func_decode::through_outlined` и `follow_tail_jumps`.
   - Длинные константы (`u64`) загружаются парой `movz` + `movk`, поэтому сканеры смещений (`store_offsets.rs`) отфильтровывают `movz`, за которыми сразу идёт `movk`.

### Windows (x64 PE)

База 64-битного PE по умолчанию - `0x140000000` (`VA = 0x140000000 + RVA`). Границы функций сканер берёт из секции исключений `.pdata` и дополнительно находит leaf-функции без unwind-записей в промежутках (`crates/phencord-sigscan/src/pe.rs`).

1. Инспекция функций и байтов PE из скрипта или теста с помощью уже подключённого в проекте крейта `iced-x86`.
   - См. готовый пример декодера прямо в [`crates/phencord-sigscan/src/locate_plugins/taskbar_badge.rs`](../crates/phencord-sigscan/src/locate_plugins/taskbar_badge.rs) - `Decoder::with_ip(64, bytes, start, DecoderOptions::NONE)` + `dec.get_constant_offsets(&insn)`.
   - Для быстрого дизассемблирования на Windows также подходят `llvm-objdump` (если установлен LLVM) или пакет `pefile` + `capstone` в Python по точному RVA/смещению секции `.text`.
2. Особенности Windows x64 ABI и PE.
   - Аргументы передаются в `rcx, rdx, r8, r9`, далее через стек (`[rsp + 0x28]` с учётом 32-байтной shadow space).
   - При `sret` указатель возврата лежит сразу в `rcx`, а параметры пользователя сдвигаются (`rdx, r8, r9, ...`). Для 5+ аргументов компилятор MSVC/LLVM на Win64 часто не делает хвостовую оптимизацию `jmp`, а ставит `call` прямо перед эпилогом и `ret` - см. учёт этого в `final_tail_jump` (`locate_fakenitro/mod.rs`).
   - Ссылки на строки и глобалы могут идти не напрямую `lea reg, [rip + disp32]`, а через таблицу указателей / релокации (`find_code_refs` раскрывает 1 уровень косвенности через `img.relocs` и `add_indirect_slots`).

---

## 4. Типовой алгоритм починки любого упавшего локатора

### Шаг 1. Проверьте якорные строки и таблицы

Посмотрите в коде локатора, на какую строку или байтовый шаблон он опирается (например `"2026-11-phoenix-app-access"`, `"canStreamWithSettings"`, `"PREMIUM_LOCKED"`, `"tray.pngtray-unread.png"`, `"VOICE_STATE_UPDATE"`). Проверьте в бинарнике, сохранилась ли сама строка в `.rodata` / `.rdata`.
- Если строка исчезла или переименовалась - найдите соседний стабильный идентификатор в той же UI-панели или модуле (пример в `2.0.101686`: `"set-devmode"` исчез, его заменили `"phoenix-upload-logs"` и `"favorites-cleanup"` / `"gn-mute-until"`).
- Если строка есть, но `refs` пуст - проверьте, не обёрнута ли строка в статическую структуру (дескриптор `(&str) = { ptr, len }` внутри большей структуры, ссылка идёт на заголовок `slot - 0x10`, или на указатель на этот дескриптор в GOT / `.data`).

### Шаг 2. Дизассемблируйте точку входа и проверьте 4 вещи

1. **Границы и размер функции.** Часто после рефакторинга функция становится больше (лимит вроде `<= 0x80` или `<= 0x90` отсекает её), либо наоборот перестаёт быть обёрткой с `final_tail_jump` и компилируется напрямую.
2. **Инлайн и outlining.** Если helper исчез из графа вызовов, значит либо его заинлайнили в родителя (пример: `Vec::push` превратился в inline-проверку `len == cap` + вызов `RawVec::grow_one`), либо его разбили на `ctx_builder` и `parent_wrapper` (пример: `sticker_send_reason` в `2.0.101321`).
3. **Сдвиг смещений и констант в структурах.** Сравните первые ~40 инструкций функции и записей в `sret`-буфер на старом и новом бинарнике (`build_user_caps` / `UserCapabilities`: при появлении одного нового флага размер `0x58` остался прежним, поля до `+0x4e` не изменились, а `stream_t1`/`stream_t2` сместились с `0x4f`/`0x50` на `0x50`/`0x51`).
4. **Смена ABI параметров.** Особое внимание для больших Rust-значений и срезов на macOS/Windows: `&str` может начать передаваться по указателю `&&str` (`[ptr, len]` на стеке, как случилось в `json_str_to_value_indirect`), а не двумя регистрами `(ptr, len)`. Несовпадение ABI даёт мгновенный крэш при вызове детура, поэтому при починке сискана обязательно сверяйте сигнатуру функции в дизассемблере с сигнатурой `unsafe extern "C" fn` в `phencord-loader`.

### Шаг 3. Проверьте побочные декои

В огромном бинарнике (`235-317 MiB`) расширение диапазонов легко цепляет ложные функции.
- Если в функции есть внутренний `jmp`/`b`, не принимайте его за хвостовой переход (`tail jump`) - проверяйте, что цель перехода находится строго за пределами `[range.start .. range.end)`.
- Если в обработчике gateway-события появились посторонние обращения к полям `State` (как в `VOICE_STATE_UPDATE` на `2.0.101321`), не используйте единый `max - min <= 0x28` по всем кандидатам без разбиения на кластеры (`unique_cluster_min`).
- Всегда держите цепочку приоритетов: сначала старый точный способ (если он отработал), затем новый фолбэк. Так сохраняется совместимость между версиями Discord.

---

## 5. Каталог реальных кейсов (`2.0.101321` и `2.0.101686`)

Этот перечень показывает, как уже чинились конкретные сбои:

1. **`access_gate` (`no code references resolved to access gate functions` на macOS и Windows `2.0.101686`).**
   - *Причина.* Компилятор стал ссылаться не на саму пару `(ptr, len)` имени эксперимента `"2026-11-phoenix-app-access"`, а на начало внешней структуры `slot - 0x10` и через косвенные указатели в секции данных.
   - *Решение.* В [`locate/mod.rs`](../crates/phencord-sigscan/src/locate/mod.rs) добавлен `find_access_gate_slots`, собирающий как прямые `(&str)`-слоты, так и `slot - 0x10` с 1 уровнем косвенности (`add_indirect_slots`), с приоритетом прямых слотов при их наличии.

2. **`fake_nitro` (`6-8/17`, каскад от `can_stream_core` и `emoji_disabled_reason`).**
   - *Причина 1.* В `UserCapabilities` (`0x58` байт) `stream_t1` / `stream_t2` сдвинулись с `0x4f`/`0x50` на `0x50`/`0x51`. Проверка `looks_like_can_stream_core` упала, из-за чего каскадно не нашлись `caps`, `stream`, `themes` и `sticker_send`.
   - *Решение 1.* В [`locate_fakenitro/mod.rs`](../crates/phencord-sigscan/src/locate_fakenitro/mod.rs) добавлен `detect_stream_t1_off` (возвращает `Some(0x4f)` или `Some(0x50)` и сохраняет в `FakeNitroSigs::stream_t1_off`), а в [`plugins/fakenitro/hooks.rs`](../plugins/fakenitro/hooks.rs) и [`verdict.rs`](../plugins/fakenitro/verdict.rs) рантайм использует динамический `STREAM_T1_OFF`.
   - *Причина 2.* `emoji_disabled_reason` перестал быть хвостовой обёрткой (`final_tail_jump` возвращал `None`), что каскадно ломало `emoji`, `ctx`, `feat`, `perms` и `sticker`. При этом `sticker_pack_disabled` ушёл из пары вызовов в отдельную функцию с битовой маской `#0x145d`.
   - *Решение 2.* В [`locate_fakenitro/premium.rs`](../crates/phencord-sigscan/src/locate_fakenitro/premium.rs) добавлен фолбэк на прямой вызов `dst` размером `>= 0x40` и поиск `sticker_pack_disabled` в окне `+-0x40_000` от `emoji_disabled_reason` по маске `#0x145d` и вызову premium store.

3. **`fake_nitro.sticker_send_reason_rva` (`None` на Windows `2.0.101321`).**
   - *Причина.* Построитель контекста стикера был вынесен в отдельную функцию (`<= 0x180` байт, зовёт `build_user_caps`), а сама проверка `sticker_send_reason` вызывается этажом выше в родительской обёртке (`<= 0x100` байт).
   - *Решение.* В [`locate_fakenitro/stickers.rs`](../crates/phencord-sigscan/src/locate_fakenitro/stickers.rs) добавлен двухступенчатый фолбэк через `func_decode::find_callers` по компактным `ctx_wrappers`.

4. **`plugin_hooks.tray_unread_patch` (`None` на Windows `2.0.101321` и `2.0.101686`).**
   - *Причина.* Вместо чтения флага в `al` прямо перед `lea rcx, [tray_names]` функция начала получать индекс иконки параметром `dl` и собирать на стеке массив `&str` структур размером по 16 байт. Элемент `1` инициализируется тремя инструкциями (`lea rax, [rip -> "tray-unread.png"]; mov [rbp+off], rax; mov qword ptr [rbp+off+8], 15`).
   - *Решение.* В [`locate_plugins/taskbar_badge.rs`](../crates/phencord-sigscan/src/locate_plugins/taskbar_badge.rs) добавлен фолбэк `x64::unread_table_entry`, который перенаправляет `disp32` на `-8` (`"tray.png"`) и меняет длину с `15` на `8`.

5. **`actions.store.voice_guilds_off` (`None` на Windows `2.0.101321`).**
   - *Причина.* Внутри обработчика `VOICE_STATE_UPDATE` появился второй крупный вызов с двумя смещениями `{0x2d38, 0x2d48}`, из-за чего единый диапазон всех кандидатов превысил `0x28` и `single_cluster_min` отказал.
   - *Решение.* В [`locate_actions/store_offsets.rs`](../crates/phencord-sigscan/src/locate_actions/store_offsets.rs) выделена общая кластеризация `unique_cluster_min` (`<= 0x28` внутри кластера, >= 3 полей), выбирающая реальный кластер `HashMap` `voice_guilds`.

---

## 6. Чеклист перед завершением починки

1. Добавьте минимальный синтетический юнит-тест в соответствующий `tests*.rs` (`phencord-sigscan`), воспроизводящий старый и новый машинный код (Arm64 и/или x64 PE), а также негативный кейс (decoy / неправильное смещение должен возвращать `None`).
2. Прогоните тесты и строгий `clippy` на всех фичах и таргетах (особенно важно на macOS, чтобы не сломать `x86_64`-код под `#[cfg(all(test, ...))]`).

```bash
cargo test --workspace
cargo test -p phencord-sigscan --features all-targets
cargo clippy --workspace --all-targets -- -D warnings
```

3. Проверьте `phencord check` на целевом обновлении Discord и на предыдущем бинарнике (при наличии) на **macOS** и **Windows**: ни одного `[FAIL]` или неожиданного `[WARN]`, а смещения структур в рантайм-хуках совпадают с дизассемблером.
