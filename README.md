# caffeinate-win-portable

Windows port of `caffeinate.c` (Apple, 2010), written in Rust. It prevents Windows from sleeping during an operation, **without administrator rights**.

## How it works

The program uses Win32 power requests (`PowerCreateRequest` / `PowerSetRequest` / `PowerClearRequest`) instead of `SetThreadExecutionState`: the same model as the original's IOKit assertions — a process-owned object with a readable reason, released when the process dies.

Waiting is handled by a single `WaitForMultipleObjects` loop on the main thread using waitable timers: no waiter threads are created.

## Usage

```
caffeinate.exe [-mdisu] [-h] [-t seconds] [-w PID] [command ...]
```

With no arguments, prevents idle sleep until the program is closed.

| Option | Effect |
|---|---|
| `-i` | `SystemRequired` — prevents idle system sleep |
| `-d` | `DisplayRequired` — keeps the display on (automatically adds `SystemRequired`, as required by Microsoft) |
| `-s` | `SystemRequired` on AC power only |
| `-u` | `ExecutionRequired` — user activity, limited to 5 s when `-t` is not given |
| `-m` | Accepted but ignored: no Windows equivalent for `PreventDiskIdle` |
| `-t N` | Duration in seconds |
| `-w PID` | Waits for the given PID to exit (ignored when a command is supplied) |

With a command, protection lasts until the **later** of the two deadlines: the `-t` timeout or the end of the command. For example, `caffeinate -t 2 cmd /c ping -n 6 127.0.0.1` protects for ~5 s, and `caffeinate -t 7 ... ping -n 4 ...` for ~7 s.

## Installation

- **Portable**: copy `caffeinate.exe` anywhere.
- **User installer**: `installer/caffeinate-setup.exe` (generated with Inno Setup). Installs into `%LOCALAPPDATA%\Programs\Caffeinate` and adds that folder to the user PATH (`HKCU\Environment`). No administrator rights, no `HKLM` keys, no service.

## Building

```powershell
cargo build --release
```

Requires Rust with the `windows-gnu` toolchain and a MinGW GCC (for example WinLibs). The release profile enables LTO, `codegen-units = 1`, `strip` and `panic = "abort"`.

To rebuild the installer:

```powershell
Copy-Item target\release\caffeinate.exe installer\caffeinate.exe
& "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" installer\caffeinate.iss
Compress-Archive installer\caffeinate.exe,installer\README.txt,installer\APSL-2.0.txt,installer\LICENSE-MIT.txt -DestinationPath caffeinate-portable.zip
```

Run the unit tests with `cargo test`.

## Observing requests

Start `caffeinate` in a normal terminal, then run in an **administrator** terminal:

```
powercfg /requests
```

## Windows-specific limitations

- Explicit sleep (button, lid, Start menu) cancels the requests: no software can prevent it.
- In Modern Standby on battery, `System`/`Execution` requests are removed after the sleep timeout.
- `-m` has no equivalent; `-s` only applies on AC power.
- An administrator can override a request with `powercfg /requestsoverride`.

## License

`caffeinate_win.rs` and the binary are derived works of `caffeinate.c` (Apple) and remain under **APSL 2.0** (`installer/APSL-2.0.txt`), per section 2.2. The installer and documentation are under **MIT** (`LICENSE-MIT.txt`) as a "Larger Work" in the sense of APSL section 4.
