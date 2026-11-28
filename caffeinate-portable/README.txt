CAFFEINATE for Windows - portable package
=========================================

Version : 1.0 (Rust port of caffeinate.c, Apple, 2010)
Target  : Windows 10 / 11 and equivalent Server editions (x86_64, UCRT provided by the OS)
License : APSL 2.0 for the binary (APSL-2.0.txt); MIT for the installer
          script and the documentation (LICENSE-MIT.txt).


WHAT IS IT?
-----------
"caffeinate" prevents Windows from putting the machine to sleep during a
given operation. It is the Windows port of Apple's caffeinate utility (2010).
It uses Win32 power requests (PowerCreateRequest / PowerSetRequest), the same
model as the original assertions: an object owned by the process, with a
readable reason, released when the process dies. There are no waiter threads:
a single WaitForMultipleObjects loop handles all timeouts and process waits.


INSTALLATION
------------
None. Copy the folder or caffeinate.exe wherever you like (hard disk, USB
stick, etc.) and run it. No administrator rights are required, no registry
keys are written, no service is installed.

To use it from any terminal, simply add the folder to your PATH, or place
caffeinate.exe in a folder that is already in your PATH.


USAGE
-----
    caffeinate.exe [-mdisu] [-h] [-t seconds] [-w PID] [command ...]

With no arguments, prevents idle sleep until the program is closed.

Examples:
    caffeinate.exe -t 10
        Prevent sleep for 10 seconds.

    caffeinate.exe -d -t 5
        Keep the display on and the system awake for 5 seconds.

    caffeinate.exe -i -w 4242
        Prevent sleep until process PID 4242 exits.

    caffeinate.exe -i notepad.exe
        Launch notepad and keep the system awake for its lifetime.

    caffeinate.exe -h
        Show help.

Options:
    -i  SystemRequired   - prevent idle system sleep
    -d  DisplayRequired  - keep the display on (also adds SystemRequired,
                           as required by Microsoft)
    -s  SystemRequired   - on AC power only
    -u  ExecutionRequired - declare user activity (5 seconds)
    -m  ignored          - no Windows equivalent for PreventDiskIdle
    -t  seconds          - duration; with a command, protection lasts until
                           the later of -t and the end of the command
    -w  PID              - wait for the PID to exit; ignored with a command


OBSERVING REQUESTS
------------------
    1. Start caffeinate.exe in a normal terminal.
    2. In an ADMINISTRATOR terminal: powercfg /requests

You will see, for example:
    DISPLAY:
        [PROCESS] ...\caffeinate.exe
            caffeinate asserting for 5 secs
    SYSTEM:
        [PROCESS] ...\caffeinate.exe
            caffeinate asserting for 5 secs

The terminal must stay open for the duration given by -t.


LIMITS (specific to Windows, not to this program)
-------------------------------------------------
* Explicit sleep (power button, lid, Start menu > Sleep) cancels the
  requests: no software can prevent it.
* In Modern Standby on battery, System/Execution requests are removed 5
  minutes after the sleep timeout expires.
* -s is applied only on AC power, for lack of a native Windows equivalent.
* -m has no equivalent: the option is accepted but ignored with a message.
* An administrator can override a request with powercfg /requestsoverride.


SOURCE CODE AND LICENSE
-----------------------
This binary is a derived work of caffeinate.c (Apple) and remains subject to
the Apple Public Source License 2.0 (APSL-2.0.txt), per its section 2.2.
The Rust source is provided in the project: caffeinate_win.rs.
The installer script and documentation are under the MIT license
(LICENSE-MIT.txt): this is a "Larger Work" in the sense of APSL section 4.

Rebuild (Rust 1.100+, windows-gnu toolchain, GCC/WinLibs):
    cargo build --release --bin caffeinate
