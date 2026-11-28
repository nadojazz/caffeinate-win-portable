//! caffeinate_win.rs — port Windows de `caffeinate.c` (Apple, 2010, APSL 2.0).
//!
//! ⚠️ Fichier fourni **non compilé** (rustc/cargo absents de l'environnement).
//! Édition 2021. La licence APSL 2.0 de l'original s'applique à ce travail dérivé.
//!
//! Pourquoi `PowerCreateRequest` / `PowerSetRequest` et pas `SetThreadExecutionState` ?
//! ---------------------------------------------------------------------------------
//! Le modèle d'Apple repose sur des **assertions** : un objet possédé par le process,
//! avec une raison lisible, référencé par compteur, libéré à la mort du process.
//! `PowerCreateRequest` + `PowerSetRequest` reproduisent exactement ce modèle :
//!   - `PowerCreateRequest(REASON_CONTEXT)` → un **objet handle**, avec une **raison** ;
//!   - `PowerSetRequest(handle, type)` → **incrémente** un compteur par type ;
//!   - `PowerClearRequest(handle, type)` → décrémente ;
//!   - `CloseHandle(handle)` / mort du process → libération finale.
//! `SetThreadExecutionState`, lui, est un état **global par thread**, sans objet,
//! sans raison, sans compteur et sans propriétaire réel : ce n'est pas le même contrat.
//!
//! Correspondance des 5 assertions
//! --------------------------------
//! | Original C (`assertionMap`)         | Windows (`POWER_REQUEST_TYPE`)      |
//! |-------------------------------------|-------------------------------------|
//! | `PreventUserIdleSystemSleep` (`-i`)| `PowerRequestSystemRequired`        |
//! | `PreventUserIdleDisplaySleep` (`-d`)| `PowerRequestDisplayRequired` **+** `SystemRequired` (obligatoire d'après MS) |
//! | `PreventSystemSleep` (`-s`)         | `PowerRequestSystemRequired`, **uniquement sur secteur** (approximation : Windows n'a pas de requête « AC only ») |
//! | `UserIsActive` (`-u`)               | `PowerRequestExecutionRequired` (5 s par défaut) |
//! | `PreventDiskIdle` (`-m`)            | **aucun équivalent Windows** → requête ignorée, avec commentaire |
//!
//! Différences structurelles assumées
//! -----------------------------------
//! * Pas de `fork()` sur Windows : on `spawn()` la commande **d'abord** (pour connaître
//!   son PID et mettre la raison exacte), puis on crée les requêtes, puis on `wait()`.
//! * Les assertions de l'original ont un `timeout` géré par `powerd` ; les power requests
//!   Windows n'ont **pas** de timeout. On émule le délai par un thread qui appelle
//!   `PowerClearRequest` sur cette requête précise (donc `-u -i` ne tue pas `-i`).
//! * `-t` reste un timeout **de process** (comme le `dispatch_after` du C).
//! * `dispatch_main()` → `park()` en boucle ; les événements PROC EXIT sont des threads
//!   qui attendent `WaitForSingleObject` sur le handle du PID puis terminent le process.
//! * `SIGINT`/`SIGQUIT` ignorés par le moniteur → `SetConsoleCtrlHandler` (Ctrl+C/Break).
//!
//! Vérifié contre : nf-winbase-powercreaterequest, nf-winbase-powersetrequest,
//! ns-minwinbase-reason_context (Microsoft Learn), et CF/libdispatch pour la partie C.
//!
//! Limitations propres à Windows (documentées par Microsoft, indépendantes du code) :
//!   - les requêtes sont **annulées** par un sommeil explicite (bouton, couvercle, menu) ;
//!   - en Modern Standby sur batterie, `SystemRequired`/`ExecutionRequired` sont
//!     supprimées 5 min après l'expiration du timeout de veille ;
//!   - `AwayModeRequired` ne fonctionne qu'en S3 ;
//!   - `powercfg /requestsoverride` peut **ignorer** une requête (côté système).

// =============================================================================
// 1. CŒUR PUR — sans FFI, entièrement testable
// =============================================================================

pub mod core {
    use std::convert::TryFrom;
    use std::fmt;
    use std::sync::Arc;

    /// `POWER_REQUEST_TYPE` (winbase.h). Valeurs vérifiées dans le SDK.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum RequestType {
        Display,   // 0
        System,    // 1
        AwayMode,  // 2
        Execution, // 3
    }

    impl RequestType {
        pub fn as_i32(self) -> i32 {
            match self {
                RequestType::Display   => 0,
                RequestType::System    => 1,
                RequestType::AwayMode  => 2,
                RequestType::Execution => 3,
            }
        }
    }

    pub const POWER_REQUEST_CONTEXT_VERSION: u32 = 0;
    pub const POWER_REQUEST_CONTEXT_SIMPLE_STRING: u32 = 0x0000_0001;

    /// Comment une assertion de l'original se traduit en power request Windows.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct RequestPlan {
        pub primary: RequestType,
        /// Microsoft : `DisplayRequired` doit être accompagné de `SystemRequired`.
        pub also_system: bool,
        /// `-s` est valide seulement sur secteur (approximation de `PreventSystemSleep`).
        pub ac_only: bool,
    }

    /// Masque de bits plutôt qu'une enum : c'est un ensemble de drapeaux.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Flags(pub u8);

    impl Flags {
        pub const IDLE: Flags = Flags(1 << 0);
        pub const DISPLAY: Flags = Flags(1 << 1);
        pub const SYSTEM: Flags = Flags(1 << 2);
        pub const USER_ACTIVE: Flags = Flags(1 << 3);
        pub const DISK: Flags = Flags(1 << 4);

        pub fn is_empty(self) -> bool { self.0 == 0 }
        pub fn insert(&mut self, k: AssertionKind) { self.0 |= k.flag().0; }
        pub fn contains(self, k: AssertionKind) -> bool { self.0 & k.flag().0 != 0 }
    }

    /// Les 5 entrées de `assertionMap[]`, dans l'ordre du C.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum AssertionKind { Idle, Display, System, UserActive, Disk }

    pub const ASSERTION_MAP: [AssertionKind; 5] = [
        AssertionKind::Idle,
        AssertionKind::Display,
        AssertionKind::System,
        AssertionKind::UserActive,
        AssertionKind::Disk,
    ];

    impl AssertionKind {
        pub fn flag(self) -> Flags {
            match self {
                AssertionKind::Idle       => Flags::IDLE,
                AssertionKind::Display    => Flags::DISPLAY,
                AssertionKind::System     => Flags::SYSTEM,
                AssertionKind::UserActive => Flags::USER_ACTIVE,
                AssertionKind::Disk       => Flags::DISK,
            }
        }

        /// Traduction vers une power request Windows.
        /// `None` = aucun équivalent (cas de `-m`).
        pub fn request_plan(self) -> Option<RequestPlan> {
            Some(match self {
                AssertionKind::Idle => RequestPlan {
                    primary: RequestType::System, also_system: false, ac_only: false,
                },
                AssertionKind::Display => RequestPlan {
                    // « A PowerRequestSystemRequired must be taken in addition to a
                    //   PowerRequestDisplayRequired » — Microsoft Learn.
                    primary: RequestType::Display, also_system: true, ac_only: false,
                },
                AssertionKind::System => RequestPlan {
                    // Windows n'a pas de requête conditionnée par le secteur :
                    // on approche en ne posant la requête que si ACLineStatus == 1.
                    primary: RequestType::System, also_system: false, ac_only: true,
                },
                AssertionKind::UserActive => RequestPlan {
                    primary: RequestType::Execution, also_system: false, ac_only: false,
                },
                AssertionKind::Disk => return None, // pas d'équivalent Windows
            })
        }

        fn from_option(ch: char) -> Option<Self> {
            Some(match ch {
                'm' => AssertionKind::Disk,
                'd' => AssertionKind::Display,
                'i' => AssertionKind::Idle,
                's' => AssertionKind::System,
                'u' => AssertionKind::UserActive,
                _ => return None,
            })
        }
    }

    // Chaînes du C ; le `LocalizationBundlePath` devient une simple chaîne Windows.
    pub const ASSERTION_NAME: &str = "caffeinate command-line tool";
    pub const HUMAN_READABLE_REASON: &str = "THE CAFFEINATE TOOL IS PREVENTING SLEEP.";
    pub const USER_ACTIVE_DEFAULT_TIMEOUT: u64 = 5;

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct Options {
        pub flags: Flags,
        /// `None` = pas de timeout (équivalent du `timeout == 0` du C).
        pub timeout: Option<u64>,
        pub waitforpid: Option<i32>,
        pub command: Vec<String>,
    }

    impl Default for Options {
        fn default() -> Self {
            Options { flags: Flags(0), timeout: None, waitforpid: None, command: Vec::new() }
        }
    }

    impl Options {
        /// Avec une commande, `-t` ne limite **pas** les assertions : caffeinate
        /// reste actif jusqu'à la fin de la commande **et** de `-t` — c'est la
        /// dernière des deux échéances qui libère la requête (voir `windows::run()`).
        pub fn base_timeout(&self) -> Option<u64> {
            if self.command.is_empty() { self.timeout } else { None }
        }

        /// Un timeout **par assertion** (bug #5 du C : `-u` fuyait sur `-m`).
        pub fn assertion_timeouts(&self) -> Vec<(AssertionKind, Option<u64>)> {
            let base = self.base_timeout();
            ASSERTION_MAP
                .iter().copied()
                .filter(|k| self.flags.contains(*k))
                .map(|k| {
                    let t = match (k, base) {
                        (AssertionKind::UserActive, None) => Some(USER_ACTIVE_DEFAULT_TIMEOUT),
                        _ => base,
                    };
                    (k, t)
                })
                .collect()
        }
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum ParseResult { Run(Options), Help }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum ParseError {
        UnknownOption(char),
        MissingValue(char),
        InvalidNumber(String),
        PidOutOfRange(String),
    }

    impl fmt::Display for ParseError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                ParseError::UnknownOption(c) => write!(f, "option inconnue : -{}", c),
                ParseError::MissingValue(c)  => write!(f, "valeur manquante pour -{}", c),
                ParseError::InvalidNumber(s) => write!(f, "nombre invalide : {:?}", s),
                ParseError::PidOutOfRange(s) => write!(f, "PID hors limites : {:?}", s),
            }
        }
    }

    /// `strtol(optarg, NULL, 0)` mais strict : base 0, sans junk, sans signe, sans débordement.
    pub fn parse_number(s: &str) -> Result<u64, ParseError> {
        let s = s.trim();
        if s.is_empty() || s.starts_with('-') || s.starts_with('+') {
            return Err(ParseError::InvalidNumber(s.to_string()));
        }
        let (radix, digits) = if let Some(r) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
            (16, r)
        } else if let Some(r) = s.strip_prefix("0o").or_else(|| s.strip_prefix("0O")) {
            (8, r)
        } else if s.len() > 1 && s.starts_with('0') {
            (8, &s[1..])
        } else {
            (10, s)
        };
        if digits.is_empty() { return Err(ParseError::InvalidNumber(s.to_string())); }
        u64::from_str_radix(digits, radix).map_err(|_| ParseError::InvalidNumber(s.to_string()))
    }

    /// Équivalent de `getopt(argc, argv, "mdhisut:w:")` en Rust typé.
    pub fn parse_args(args: &[String]) -> Result<ParseResult, ParseError> {
        let mut o = Options::default();
        let mut i = 1usize;
        let mut end_of_options = false;

        while i < args.len() {
            let a = &args[i];
            if end_of_options || a == "-" || !a.starts_with('-') {
                o.command.extend(args[i..].iter().cloned());
                break;
            }
            if a == "--" { end_of_options = true; i += 1; continue; }

            let bytes = a.as_bytes();
            let mut j = 1usize;
            while j < bytes.len() {
                let ch = bytes[j] as char;
                match ch {
                    'h' => return Ok(ParseResult::Help),
                    c if AssertionKind::from_option(c).is_some() => {
                        o.flags.insert(AssertionKind::from_option(c).unwrap());
                        j += 1;
                    }
                    't' | 'w' => {
                        let rest = &a[j + 1..];
                        let value = if !rest.is_empty() {
                            rest.to_string()
                        } else {
                            i += 1;
                            args.get(i).cloned().ok_or(ParseError::MissingValue(ch))?
                        };
                        let n = parse_number(&value)?;
                        if ch == 't' {
                            o.timeout = if n == 0 { None } else { Some(n) };
                        } else if n == 0 {
                            o.waitforpid = None;
                        } else {
                            o.waitforpid = Some(
                                i32::try_from(n).map_err(|_| ParseError::PidOutOfRange(value.clone()))?
                            );
                        }
                        j = bytes.len();
                    }
                    _ => return Err(ParseError::UnknownOption(ch)),
                }
            }
            i += 1;
        }

        if o.flags.is_empty() { o.flags = Flags::IDLE; }
        if !o.command.is_empty() { o.waitforpid = None; } // man : « ignored with utility »

        Ok(ParseResult::Run(o))
    }

    /// Reproduction des quatre branches de `assertionDetails[128]`.
    /// `pid` = PID de la commande (ou PID courant si aucune commande).
    pub fn detail_string(o: &Options, pid: i32) -> String {
        if let Some(cmd) = o.command.first() {
            format!("caffeinate asserting on behalf of '{}' (pid {})", cmd, pid)
        } else if let Some(p) = o.waitforpid {
            match o.timeout {
                Some(t) => format!("caffeinate asserting on behalf of Process ID {} for {} secs", p, t),
                None    => format!("caffeinate asserting on behalf of Process ID {}", p),
            }
        } else if let Some(t) = o.timeout {
            format!("caffeinate asserting for {} secs", t)
        } else if o.flags.contains(AssertionKind::UserActive) {
            "caffeinate asserting forever (user-active assertion limited to 5 secs)".to_string()
        } else {
            "caffeinate asserting forever".to_string()
        }
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum Lifecycle {
        Forever,
        Timeout(u64),
        WaitPid(i32),
        TimeoutOrWaitPid { timeout: u64, pid: i32 },
        Command(Vec<String>),
    }

    pub fn lifecycle(o: &Options) -> Lifecycle {
        if !o.command.is_empty() { return Lifecycle::Command(o.command.clone()); }
        match (o.timeout, o.waitforpid) {
            (None, None)       => Lifecycle::Forever,
            (Some(t), None)    => Lifecycle::Timeout(t),
            (None, Some(p))    => Lifecycle::WaitPid(p),
            (Some(t), Some(p)) => Lifecycle::TimeoutOrWaitPid { timeout: t, pid: p },
        }
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct CreatedAssertion {
        pub kind: AssertionKind,
        pub timeout: Option<u64>,
        /// `Arc<str>` : une seule allocation pour toutes les assertions.
        pub details: Arc<str>,
        /// Conservé pour la fidélité avec l'original ; sur Windows l'info est déjà
        /// dans `details`, qui devient la `REASON_CONTEXT::SimpleReasonString`.
        pub on_behalf_of: Option<i32>,
    }

    pub trait AssertionSink {
        fn create(&mut self, a: CreatedAssertion) -> Result<(), String>;
    }

    pub fn create_all<S: AssertionSink>(sink: &mut S, o: &Options, pid: i32) -> Result<(), String> {
        let details: Arc<str> = Arc::from(detail_string(o, pid));
        for (kind, timeout) in o.assertion_timeouts() {
            sink.create(CreatedAssertion {
                kind,
                timeout,
                details: Arc::clone(&details),
                on_behalf_of: o.waitforpid,
            })?;
        }
        Ok(())
    }

    pub fn usage() -> &'static str {
        "usage: caffeinate.exe [-mdisu] [-h] [-t timeout] [-w Process ID] [command arguments...]"
    }
}

// =============================================================================
// 2. FFI Win32 — kernel32.dll
// =============================================================================

#[cfg(target_os = "windows")]
mod ffi {
    use std::ffi::c_void;

    pub type HANDLE = *mut c_void;
    pub type HMODULE = *mut c_void;
    pub type LPWSTR = *mut u16;
    pub type BOOL = i32;
    // Windows est LLP64 : DWORD et ULONG font toujours 32 bits.
    pub type DWORD = u32;
    pub type ULONG = u32;
    pub type BYTE = u8;

    pub const WAIT_OBJECT_0: DWORD = 0;
    pub const WAIT_FAILED: DWORD = u32::MAX;
    pub const INFINITE: DWORD = u32::MAX;
    pub const MAXIMUM_WAIT_OBJECTS: usize = 64;
    pub const PROCESS_SYNCHRONIZE: DWORD = 0x0010_0000;
    pub const CTRL_C_EVENT: u32 = 0;
    pub const CTRL_BREAK_EVENT: u32 = 1;

    /// `INVALID_HANDLE_VALUE` == `(HANDLE)-1` ; on le teste en `isize`.
    pub const INVALID_HANDLE_VALUE: isize = -1;

    pub fn is_invalid(h: HANDLE) -> bool { h as isize == INVALID_HANDLE_VALUE }

    /// `typedef struct _REASON_CONTEXT { ULONG Version; DWORD Flags; union { ... }; }`
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct DetailedReason {
        pub localized_reason_module: HMODULE,
        pub localized_reason_id: ULONG,
        pub reason_string_count: ULONG,
        pub reason_strings: *mut LPWSTR,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub union Reason {
        pub detailed: DetailedReason,
        pub simple: LPWSTR,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct ReasonContext {
        pub version: ULONG,
        pub flags: DWORD,
        pub reason: Reason,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct SystemPowerStatus {
        pub ac_line_status: BYTE,       // 0 = secteur coupé, 1 = secteur, 255 = inconnu
        pub battery_flag: BYTE,
        pub battery_life_percent: BYTE,
        pub system_status_flag: BYTE,
        pub battery_life_time: DWORD,
        pub battery_full_life_time: DWORD,
    }

    pub type CtrlHandler = extern "system" fn(u32) -> BOOL;

    #[link(name = "kernel32")]
    extern "system" {
        pub fn PowerCreateRequest(context: *mut ReasonContext) -> HANDLE;
        pub fn PowerSetRequest(request: HANDLE, request_type: i32) -> BOOL;
        pub fn PowerClearRequest(request: HANDLE, request_type: i32) -> BOOL;
        pub fn CloseHandle(handle: HANDLE) -> BOOL;
        pub fn OpenProcess(desired_access: DWORD, inherit_handle: BOOL, process_id: DWORD) -> HANDLE;
        pub fn GetSystemPowerStatus(status: *mut SystemPowerStatus) -> BOOL;
        pub fn SetConsoleCtrlHandler(handler: Option<CtrlHandler>, add: BOOL) -> BOOL;
        pub fn GetLastError() -> DWORD;

        /// Timer one-shot auto-reset (manual_reset = 0). `name = NULL`.
        pub fn CreateWaitableTimerW(
            attributes: *const c_void,
            manual_reset: BOOL,
            name: *const u16,
        ) -> HANDLE;
        /// `due_time` est un `LARGE_INTEGER` : 100 ns, négatif = relatif.
        pub fn SetWaitableTimer(
            timer: HANDLE,
            due_time: *const i64,
            period: i32,
            completion_routine: Option<extern "system" fn(*mut c_void, DWORD, DWORD)>,
            completion_arg: *mut c_void,
            resume: BOOL,
        ) -> BOOL;
        pub fn WaitForMultipleObjects(
            count: DWORD,
            handles: *const HANDLE,
            wait_all: BOOL,
            milliseconds: DWORD,
        ) -> DWORD;
    }
}

// =============================================================================
// 3. Backend Windows : power requests avec RAII + attente
// =============================================================================

#[cfg(target_os = "windows")]
mod windows {
    use crate::core::*;
    use crate::ffi;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::AsRawHandle;
    use std::process::{Child, Command};

    /// Handle Win32 possédé : fermé exactement une fois, au `Drop`.
    #[derive(Debug)]
    struct OwnedHandle(usize);

    impl OwnedHandle {
        fn as_ptr(&self) -> ffi::HANDLE { self.0 as ffi::HANDLE }
    }

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            unsafe { ffi::CloseHandle(self.as_ptr()) };
        }
    }

    /// Un objet `PowerCreateRequest` peut porter **plusieurs** types de requêtes.
    /// Le handle est fermé par `OwnedHandle` ; ce `Drop` ne fait que déposer
    /// les requêtes. Plus de thread, donc plus besoin d'atomiques.
    struct RequestSet {
        handle: OwnedHandle,
        entries: Vec<i32>,
    }

    impl RequestSet {
        fn new(handle: ffi::HANDLE) -> Self {
            RequestSet { handle: OwnedHandle(handle as usize), entries: Vec::new() }
        }

        fn has(&self, ty: i32) -> bool {
            self.entries.contains(&ty)
        }

        fn set(&mut self, ty: i32) -> bool {
            if self.has(ty) { return true; } // un compteur par type suffit
            let ok = unsafe { ffi::PowerSetRequest(self.handle.as_ptr(), ty) } != 0;
            if ok { self.entries.push(ty); }
            ok
        }

        /// Dépose tous les types du groupe. Idempotent : `drain` vide la liste.
        fn clear_all(&mut self) {
            for ty in self.entries.drain(..) {
                unsafe { ffi::PowerClearRequest(self.handle.as_ptr(), ty) };
            }
        }
    }

    impl Drop for RequestSet {
        fn drop(&mut self) {
            self.clear_all();
        }
    }

    /// Crée un objet `PowerCreateRequest` avec la raison affichée par `powercfg`.
    fn create_set(reason: &str) -> Result<RequestSet, String> {
        let mut wide: Vec<u16> = OsStr::new(reason).encode_wide().chain(Some(0)).collect();
        let mut ctx = ffi::ReasonContext {
            version: crate::core::POWER_REQUEST_CONTEXT_VERSION,
            flags: crate::core::POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            reason: ffi::Reason { simple: wide.as_mut_ptr() },
        };
        let handle = unsafe { ffi::PowerCreateRequest(&mut ctx) };
        if ffi::is_invalid(handle) || handle.is_null() {
            return Err(format!(
                "PowerCreateRequest a échoué (GetLastError={})",
                unsafe { ffi::GetLastError() }
            ));
        }
        Ok(RequestSet::new(handle))
    }

    /// `ACLineStatus == 1` → sur secteur. En cas d'échec de l'API, on reste permissif.
    fn on_ac_power() -> bool {
        unsafe {
            let mut s: ffi::SystemPowerStatus = std::mem::zeroed();
            if ffi::GetSystemPowerStatus(&mut s) == 0 { return true; }
            s.ac_line_status == 1
        }
    }

    /// Délai relatif pour `SetWaitableTimer`, en unités de 100 ns.
    /// 0 signifierait « timer jamais armé » : on borne donc à 1 tick, et on
    /// sature à `i64::MAX` pour les très grandes durées.
    pub(crate) fn due_ticks(secs: u64) -> i64 {
        let ticks = (secs as u128 * 10_000_000)
            .min(i64::MAX as u128)
            .max(1) as i64;
        -ticks
    }

    /// Timer waitable one-shot, auto-reset. Fermer le handle annule le timer.
    struct WaitableTimer(OwnedHandle);

    impl WaitableTimer {
        fn after(secs: u64) -> Result<Self, String> {
            let handle = unsafe {
                ffi::CreateWaitableTimerW(std::ptr::null(), 0, std::ptr::null())
            };
            if handle.is_null() || ffi::is_invalid(handle) {
                return Err(format!(
                    "CreateWaitableTimerW a échoué (GetLastError={})",
                    unsafe { ffi::GetLastError() }
                ));
            }
            let timer = WaitableTimer(OwnedHandle(handle as usize));
            let due = due_ticks(secs);
            let ok = unsafe {
                ffi::SetWaitableTimer(
                    timer.0.as_ptr(), &due, 0, None,
                    std::ptr::null_mut(), 0,
                )
            };
            if ok == 0 {
                return Err(format!(
                    "SetWaitableTimer a échoué (GetLastError={})",
                    unsafe { ffi::GetLastError() }
                ));
            }
            Ok(timer)
        }

        fn as_ptr(&self) -> ffi::HANDLE {
            self.0.as_ptr()
        }
    }

    /// Possède les objets `PowerCreateRequest`, **regroupés par timeout**.
    /// Tous les types partageant le même timeout vivent sur le même objet :
    /// `-mdisu` passe de 5 objets / 6 `PowerSetRequest` à 2 objets / 3 requêtes
    /// (l'assertion `-u` garde son propre délai de 5 s).
    struct Group {
        timeout: Option<u64>,
        set: RequestSet,
        timer: Option<WaitableTimer>,
    }

    pub struct WinSink {
        groups: Vec<Group>,
        /// Une seule lecture de `GetSystemPowerStatus` pour tout le process.
        on_ac: bool,
    }

    impl WinSink {
        pub fn new() -> Self {
            WinSink { groups: Vec::new(), on_ac: on_ac_power() }
        }

        /// Un timer waitable par groupe, armé après toutes les créations.
        /// Aucun thread : c'est `run()` qui attend les handles.
        pub fn arm_timeouts(&mut self) -> Result<(), String> {
            for group in &mut self.groups {
                if let Some(secs) = group.timeout {
                    group.timer = Some(WaitableTimer::after(secs)?);
                }
            }
            Ok(())
        }

        /// Dépose toutes les requêtes d'un groupe quand son timer a sonné.
        pub fn clear_group(&mut self, index: usize) {
            self.groups[index].set.clear_all();
        }
    }

    impl AssertionSink for WinSink {
        fn create(&mut self, a: CreatedAssertion) -> Result<(), String> {
            let plan = match a.kind.request_plan() {
                Some(p) => p,
                None => {
                    // `-m` : `PreventDiskIdle` n'a pas d'équivalent Win32. On ne
                    // fabrique pas une fausse requête « system required » (trop forte).
                    eprintln!("caffeinate: -m : aucun équivalent Windows pour PreventDiskIdle, ignoré");
                    return Ok(());
                }
            };
            if plan.ac_only && !self.on_ac {
                eprintln!("caffeinate: -s : sur batterie, Windows n'applique pas cette requête");
                return Ok(());
            }

            // Microsoft : DisplayRequired doit être couplé à SystemRequired.
            let mut types = vec![plan.primary.as_i32()];
            if plan.also_system { types.push(RequestType::System.as_i32()); }

            // Réutilise l'objet du même timeout, ou en crée un seul.
            let idx = match self.groups.iter().position(|g| g.timeout == a.timeout) {
                Some(i) => i,
                None => {
                    self.groups.push(Group {
                        timeout: a.timeout,
                        set: create_set(&a.details)?,
                        timer: None,
                    });
                    self.groups.len() - 1
                }
            };
            let group = &mut self.groups[idx];
            for ty in types {
                if !group.set.set(ty) {
                    return Err(format!(
                        "PowerSetRequest({}) a échoué (GetLastError={})",
                        ty, unsafe { ffi::GetLastError() }
                    ));
                }
            }
            Ok(())
        }
    }

    /// Ctrl+C / Ctrl+Break : le moniteur les ignore, comme le C ignorait
    /// SIGINT/SIGQUIT. La commande, elle, reçoit le signal et meurt ; `wait()`
    /// rend alors la main et les requêtes sont libérées.
    extern "system" fn ignore_ctrl(ty: u32) -> ffi::BOOL {
        if ty == ffi::CTRL_C_EVENT || ty == ffi::CTRL_BREAK_EVENT { 1 } else { 0 }
    }

    /// Ouvre le PID une seule fois, avec le droit de l'attendre.
    fn open_process(pid: i32) -> Result<OwnedHandle, String> {
        if pid <= 0 {
            return Err(format!("PID {} invalide", pid));
        }
        let handle = unsafe {
            ffi::OpenProcess(ffi::PROCESS_SYNCHRONIZE, 0, pid as u32)
        };
        if handle.is_null() || ffi::is_invalid(handle) {
            return Err(format!(
                "le PID {} n'existe pas ou n'est pas accessible", pid
            ));
        }
        Ok(OwnedHandle(handle as usize))
    }

    fn spawn(command: &[String]) -> Result<Child, String> {
        let (first, rest) = command.split_first().ok_or_else(|| "commande vide".to_string())?;
        Command::new(first)
            .args(rest)
            .spawn()
            .map_err(|e| format!("{} : {}", first, e))
    }

    /// `main()` + `dispatch_main()` du C, adaptés à Windows.
    /// Retourne un code de sortie ; `main()` ne fait `exit()` que si le code est non nul,
    /// afin que le `Drop` du sink s'exécute sur le chemin normal.
    pub fn run(o: Options) -> i32 {
        // Inutile sans commande à surveiller : le C n'ignorait SIGINT/SIGQUIT
        // que dans le moniteur du process fils.
        if !o.command.is_empty() {
            unsafe { ffi::SetConsoleCtrlHandler(Some(ignore_ctrl), 1); }
        }

        // fork/exec n'existe pas : on spawn d'abord pour connaître le PID et
        // pouvoir écrire la raison exacte dans `Details`.
        let mut child = if o.command.is_empty() {
            None
        } else {
            match spawn(&o.command) {
                Ok(c) => Some(c),
                Err(e) => { eprintln!("caffeinate: {}", e); return 1; }
            }
        };

        let pid_for_details = child.as_ref().map(|c| c.id() as i32)
            .unwrap_or_else(|| std::process::id() as i32);

        let mut sink = WinSink::new();
        if let Err(e) = create_all(&mut sink, &o, pid_for_details) {
            // `take()` et non un déplacement direct : `child` doit rester utilisable
            // après cette branch d'erreur potentielle.
            if let Some(mut c) = child.take() { let _ = c.kill(); }
            eprintln!("caffeinate: {}", e);
            return 1;
        }

        // Un timer waitable par groupe de requêtes, armé après toutes les créations.
        if let Err(e) = sink.arm_timeouts() {
            if let Some(mut c) = child.take() { let _ = c.kill(); }
            eprintln!("caffeinate: {}", e);
            return 1;
        }

        // `-t` : timer de fin du **process**. Avec une commande, `base_timeout()`
        // ne limite pas les assertions : on attend les DEUX sources, donc la
        // protection dure jusqu'au dernier échéancier.
        let mut exit_timer = None;
        if let Some(t) = o.timeout {
            match WaitableTimer::after(t) {
                Ok(timer) => exit_timer = Some(timer),
                Err(e) => {
                    if let Some(mut c) = child.take() { let _ = c.kill(); }
                    eprintln!("caffeinate: {}", e);
                    return 1;
                }
            }
        }

        let mut pid_handle = None;
        if let Some(p) = o.waitforpid {
            match open_process(p) {
                Ok(handle) => pid_handle = Some(handle),
                Err(e) => {
                    eprintln!("caffeinate: {}", e);
                    return 1; // FIX #8 : le C restait bloqué avec une assertion active
                }
            }
        }

        #[derive(Clone, Copy)]
        enum WaitAction {
            Child,
            Terminate,
            ClearGroup(usize),
        }

        struct WaitEntry {
            handle: ffi::HANDLE,
            action: WaitAction,
        }

        let mut entries: Vec<WaitEntry> = Vec::new();

        if let Some(c) = &child {
            entries.push(WaitEntry {
                handle: c.as_raw_handle(),
                action: WaitAction::Child,
            });
        }
        if let Some(handle) = &pid_handle {
            entries.push(WaitEntry {
                handle: handle.as_ptr(),
                action: WaitAction::Terminate,
            });
        }
        if let Some(timer) = &exit_timer {
            entries.push(WaitEntry {
                handle: timer.as_ptr(),
                action: WaitAction::Terminate,
            });
        }
        for (index, group) in sink.groups.iter().enumerate() {
            if let Some(timer) = &group.timer {
                entries.push(WaitEntry {
                    handle: timer.as_ptr(),
                    action: WaitAction::ClearGroup(index),
                });
            }
        }

        debug_assert!(entries.len() <= ffi::MAXIMUM_WAIT_OBJECTS);

        // Sources qui terminent le process : commande, `-t` et `-w`.
        // On ne sort que quand la DERNIÈRE a sonné.
        let mut terminators = entries.iter()
            .filter(|e| matches!(e.action, WaitAction::Child | WaitAction::Terminate))
            .count();

        loop {
            if entries.is_empty() {
                // Plus aucune source réveillable : « dispatch_main() ».
                loop { std::thread::park(); }
            }

            let handles: Vec<ffi::HANDLE> = entries.iter().map(|e| e.handle).collect();
            let rc = unsafe {
                ffi::WaitForMultipleObjects(
                    handles.len() as u32,
                    handles.as_ptr(),
                    0,
                    ffi::INFINITE,
                )
            };
            if rc == ffi::WAIT_FAILED {
                eprintln!(
                    "caffeinate: WaitForMultipleObjects a échoué (GetLastError={})",
                    unsafe { ffi::GetLastError() }
                );
                return 1;
            }

            let index = (rc - ffi::WAIT_OBJECT_0) as usize;
            let action = match entries.get(index) {
                Some(entry) => entry.action,
                None => {
                    eprintln!("caffeinate: index d'attente inattendu ({})", rc);
                    return 1;
                }
            };
            // Retirer la source écoulée : un handle de process reste signalé,
            // et un timer auto-reset ne sonnera qu'une fois.
            entries.remove(index);

            match action {
                WaitAction::ClearGroup(i) => {
                    // Timer one-shot : le handle reste vivant dans `sink.groups[i]`
                    // jusqu'au `Drop`, mais il n'est plus dans la liste d'attente.
                    sink.clear_group(i);
                }
                WaitAction::Child => {
                    // Commande terminée : on la récolte, mais on attend encore
                    // `-t` ou `-w` s'ils n'ont pas sonné.
                    if let Some(mut c) = child.take() { let _ = c.wait(); }
                    terminators -= 1;
                    if terminators == 0 { return 0; }
                }
                WaitAction::Terminate => {
                    terminators -= 1;
                    if terminators == 0 { return 0; }
                }
            }
        }
    }
}

// =============================================================================
// 4. main
// =============================================================================

fn main() {
    use crate::core::{parse_args, usage, ParseResult};

    let args: Vec<String> = std::env::args().collect();
    let code = match parse_args(&args) {
        Ok(ParseResult::Help) => {
            println!("{}", usage());
            0
        }
        Ok(ParseResult::Run(opts)) => {
            #[cfg(target_os = "windows")]
            { windows::run(opts) }
            #[cfg(not(target_os = "windows"))]
            {
                eprintln!("caffeinate: ce port cible Windows (PowerCreateRequest / kernel32).");
                eprintln!("{:?}", opts);
                1
            }
        }
        Err(e) => {
            eprintln!("caffeinate: {}\n{}", e, usage());
            1
        }
    };
    if code != 0 { std::process::exit(code); }
}

// =============================================================================
// 5. TESTS UNITAIRES
// =============================================================================

#[cfg(test)]
mod tests {
    use super::core::*;
    use std::convert::TryFrom;

    fn raw(words: &[&str]) -> Result<ParseResult, ParseError> {
        let mut v = vec!["caffeinate.exe".to_string()];
        v.extend(words.iter().map(|s| s.to_string()));
        parse_args(&v)
    }

    fn opts(words: &[&str]) -> Options {
        match raw(words).expect("parsing inattendu") {
            ParseResult::Run(o) => o,
            ParseResult::Help => panic!("-h inattendu"),
        }
    }

    #[derive(Default)]
    struct MockSink { created: Vec<CreatedAssertion>, fail_at: Option<usize> }

    impl AssertionSink for MockSink {
        fn create(&mut self, a: CreatedAssertion) -> Result<(), String> {
            if self.fail_at == Some(self.created.len()) { return Err("boom".to_string()); }
            self.created.push(a);
            Ok(())
        }
    }

    // --- parsing -------------------------------------------------------------

    #[test]
    fn no_flag_defaults_to_idle() {
        assert_eq!(opts(&[]).flags, Flags::IDLE);
        assert_eq!(opts(&[]).timeout, None);
        assert_eq!(opts(&[]).waitforpid, None);
        assert!(opts(&[]).command.is_empty());
    }

    #[test]
    fn clustered_short_flags() {
        let o = opts(&["-mdi"]);
        assert!(o.flags.contains(AssertionKind::Disk));
        assert!(o.flags.contains(AssertionKind::Display));
        assert!(o.flags.contains(AssertionKind::Idle));
        assert!(!o.flags.contains(AssertionKind::System));
    }

    #[test]
    fn all_five_flags() {
        let o = opts(&["-mdisu"]);
        for k in ASSERTION_MAP { assert!(o.flags.contains(k), "manque {:?}", k); }
    }

    #[test]
    fn help_is_a_result_not_an_error() {
        assert_eq!(raw(&["-h"]).unwrap(), ParseResult::Help);
    }

    #[test]
    fn timeout_attached_and_separate() {
        assert_eq!(opts(&["-t", "60"]).timeout, Some(60));
        assert_eq!(opts(&["-t60"]).timeout, Some(60));
        assert_eq!(opts(&["-t", "0"]).timeout, None);
    }

    #[test]
    fn timeout_accepts_base_zero_like_strtol() {
        assert_eq!(opts(&["-t", "0x10"]).timeout, Some(16));
        assert_eq!(opts(&["-t", "010"]).timeout, Some(8));
        assert_eq!(opts(&["-t", "0o10"]).timeout, Some(8));
    }

    #[test]
    fn timeout_rejects_junk_negative_and_overflow() {
        assert_eq!(raw(&["-t", "abc"]), Err(ParseError::InvalidNumber("abc".into())));
        assert_eq!(raw(&["-t", "5junk"]), Err(ParseError::InvalidNumber("5junk".into())));
        assert_eq!(raw(&["-t", "-5"]), Err(ParseError::InvalidNumber("-5".into())));
        assert!(matches!(raw(&["-t", "18446744073709551616"]), Err(ParseError::InvalidNumber(_))));
    }

    #[test]
    fn missing_value_is_reported() {
        assert_eq!(raw(&["-t"]), Err(ParseError::MissingValue('t')));
        assert_eq!(raw(&["-w"]), Err(ParseError::MissingValue('w')));
    }

    #[test]
    fn unknown_option_is_reported() {
        assert_eq!(raw(&["-z"]), Err(ParseError::UnknownOption('z')));
    }

    #[test]
    fn waitpid_parsed_and_validated() {
        assert_eq!(opts(&["-w", "1234"]).waitforpid, Some(1234));
        assert_eq!(opts(&["-w1234"]).waitforpid, Some(1234));
        assert_eq!(opts(&["-w", "0"]).waitforpid, None);
        assert_eq!(raw(&["-w", "abc"]), Err(ParseError::InvalidNumber("abc".into())));
        assert!(matches!(raw(&["-w", "9999999999"]), Err(ParseError::PidOutOfRange(_))));
    }

    #[test]
    fn no_stale_errno_between_w_and_t() {
        let o = opts(&["-w", "0x10", "-t", "0"]);
        assert_eq!(o.waitforpid, Some(16));
        assert_eq!(o.timeout, None);
    }

    #[test]
    fn double_dash_starts_command() {
        let o = opts(&["-i", "--", "make", "-j8"]);
        assert_eq!(o.command, vec!["make".to_string(), "-j8".to_string()]);
    }

    #[test]
    fn first_non_option_starts_command() {
        let o = opts(&["-i", "make", "-j8"]);
        assert_eq!(o.command, vec!["make".to_string(), "-j8".to_string()]);
    }

    #[test]
    fn waitpid_is_ignored_with_a_command_as_documented() {
        let o = opts(&["-w", "1234", "make"]);
        assert_eq!(o.waitforpid, None);
        assert_eq!(o.command, vec!["make".to_string()]);
    }

    #[test]
    fn usage_lists_m_and_h() {
        let u = usage();
        assert!(u.contains("-mdisu"), "{}", u);
        assert!(u.contains("-h"), "{}", u);
        assert!(u.contains("caffeinate.exe"), "{}", u);
    }

    // --- description ---------------------------------------------------------

    #[test]
    fn description_four_cases() {
        assert_eq!(detail_string(&opts(&[]), 42), "caffeinate asserting forever");
        assert_eq!(
            detail_string(&opts(&["-t", "30"]), 42),
            "caffeinate asserting for 30 secs"
        );
        assert_eq!(
            detail_string(&opts(&["-w", "777"]), 42),
            "caffeinate asserting on behalf of Process ID 777"
        );
        assert_eq!(
            detail_string(&opts(&["-w", "777", "-t", "30"]), 42),
            "caffeinate asserting on behalf of Process ID 777 for 30 secs"
        );
    }

    #[test]
    fn description_with_command_uses_child_pid() {
        // Sur Windows c'est le PID du processus spawné, pas un getppid().
        assert_eq!(
            detail_string(&opts(&["-i", "make"]), 4242),
            "caffeinate asserting on behalf of 'make' (pid 4242)"
        );
    }

    #[test]
    fn description_does_not_claim_forever_for_user_active() {
        let s = detail_string(&opts(&["-u"]), 1);
        assert!(s.contains("5 secs"), "{}", s);
    }

    // --- mapping Windows -----------------------------------------------------

    #[test]
    fn request_types_match_win32_headers() {
        assert_eq!(RequestType::Display.as_i32(), 0);
        assert_eq!(RequestType::System.as_i32(), 1);
        assert_eq!(RequestType::AwayMode.as_i32(), 2);
        assert_eq!(RequestType::Execution.as_i32(), 3);
        assert_eq!(POWER_REQUEST_CONTEXT_VERSION, 0);
        assert_eq!(POWER_REQUEST_CONTEXT_SIMPLE_STRING, 0x1);
    }

    #[test]
    fn idle_maps_to_system_required() {
        assert_eq!(
            AssertionKind::Idle.request_plan(),
            Some(RequestPlan {
                primary: RequestType::System, also_system: false, ac_only: false,
            })
        );
    }

    #[test]
    fn display_also_requires_system() {
        // Source : Microsoft Learn, PowerSetRequest — « A PowerRequestSystemRequired
        // must be taken in addition to a PowerRequestDisplayRequired ».
        let p = AssertionKind::Display.request_plan().unwrap();
        assert_eq!(p.primary, RequestType::Display);
        assert!(p.also_system);
    }

    #[test]
    fn system_request_is_ac_only() {
        let p = AssertionKind::System.request_plan().unwrap();
        assert_eq!(p.primary, RequestType::System);
        assert!(p.ac_only);
    }

    #[test]
    fn user_active_maps_to_execution() {
        assert_eq!(
            AssertionKind::UserActive.request_plan(),
            Some(RequestPlan {
                primary: RequestType::Execution, also_system: false, ac_only: false,
            })
        );
    }

    #[test]
    fn disk_has_no_windows_equivalent() {
        assert_eq!(AssertionKind::Disk.request_plan(), None);
    }

    // --- timeouts par assertion (bugs #4 et #5) -------------------------------

    #[test]
    fn user_active_is_limited_to_five_seconds_only_for_itself() {
        let o = opts(&["-u"]);
        assert_eq!(
            o.assertion_timeouts(),
            vec![(AssertionKind::UserActive, Some(USER_ACTIVE_DEFAULT_TIMEOUT))]
        );
    }

    #[test]
    fn user_active_timeout_does_not_leak_to_disk() {
        let o = opts(&["-u", "-m"]);
        let v = o.assertion_timeouts();
        assert_eq!(v[0], (AssertionKind::UserActive, Some(5)));
        assert_eq!(v[1], (AssertionKind::Disk, None));
    }

    #[test]
    fn explicit_timeout_wins_over_the_five_seconds() {
        let o = opts(&["-u", "-t", "10"]);
        assert_eq!(o.assertion_timeouts(), vec![(AssertionKind::UserActive, Some(10))]);
    }

    #[test]
    fn timeout_does_not_limit_assertions_with_a_command() {
        let o = opts(&["-t", "5", "make"]);
        assert_eq!(o.base_timeout(), None);
        assert_eq!(o.assertion_timeouts(), vec![(AssertionKind::Idle, None)]);
        assert_eq!(lifecycle(&o), Lifecycle::Command(vec!["make".to_string()]));
    }

    #[test]
    fn assertion_map_order_is_preserved() {
        assert_eq!(ASSERTION_MAP, [
            AssertionKind::Idle, AssertionKind::Display, AssertionKind::System,
            AssertionKind::UserActive, AssertionKind::Disk,
        ]);
    }

    // --- cycle de vie --------------------------------------------------------

    #[test]
    fn lifecycle_variants() {
        assert_eq!(lifecycle(&opts(&[])), Lifecycle::Forever);
        assert_eq!(lifecycle(&opts(&["-t", "5"])), Lifecycle::Timeout(5));
        assert_eq!(lifecycle(&opts(&["-w", "99"])), Lifecycle::WaitPid(99));
        assert_eq!(
            lifecycle(&opts(&["-t", "5", "-w", "99"])),
            Lifecycle::TimeoutOrWaitPid { timeout: 5, pid: 99 }
        );
        assert_eq!(
            lifecycle(&opts(&["-t", "5", "make"])),
            Lifecycle::Command(vec!["make".to_string()])
        );
    }

    // --- create_all via le sink ---------------------------------------------

    #[test]
    fn create_all_fills_the_sink() {
        let o = opts(&["-d", "-t", "5", "-w", "1234"]);
        let mut m = MockSink::default();
        create_all(&mut m, &o, 1).unwrap();
        assert_eq!(m.created, vec![CreatedAssertion {
            kind: AssertionKind::Display,
            timeout: Some(5),
            details: "caffeinate asserting on behalf of Process ID 1234 for 5 secs".into(),
            on_behalf_of: Some(1234),
        }]);
    }

    #[test]
    fn create_all_creates_one_assertion_per_flag_in_map_order() {
        let o = opts(&["-mdisu"]);
        let mut m = MockSink::default();
        create_all(&mut m, &o, 1).unwrap();
        let kinds: Vec<AssertionKind> = m.created.iter().map(|a| a.kind).collect();
        assert_eq!(kinds, vec![
            AssertionKind::Idle, AssertionKind::Display, AssertionKind::System,
            AssertionKind::UserActive, AssertionKind::Disk,
        ]);
        assert_eq!(m.created[3].timeout, Some(5));
        assert_eq!(m.created[4].timeout, None);
    }

    #[test]
    fn create_all_propagates_backend_failure() {
        let o = opts(&["-i", "-d"]);
        let mut m = MockSink { fail_at: Some(1), ..Default::default() };
        assert_eq!(create_all(&mut m, &o, 1), Err("boom".to_string()));
        assert_eq!(m.created.len(), 1);
    }

    #[test]
    fn create_all_never_sets_on_behalf_of_with_a_command() {
        let o = opts(&["-i", "make"]);
        let mut m = MockSink::default();
        create_all(&mut m, &o, 99).unwrap();
        assert_eq!(m.created[0].on_behalf_of, None);
        assert_eq!(m.created[0].details.as_ref(), "caffeinate asserting on behalf of 'make' (pid 99)");
    }

    // --- garde-fous numériques ------------------------------------------------

    #[test]
    fn parse_number_never_accepts_a_sign_or_trailing_junk() {
        assert!(parse_number("+5").is_err());
        assert!(parse_number("08").is_err());
        assert_eq!(parse_number("0"), Ok(0));
        assert_eq!(parse_number("9"), Ok(9));
        assert_eq!(parse_number("0XFF"), Ok(255));
    }

    #[test]
    fn timeout_conversion_stays_in_i64_range() {
        let huge = u64::MAX;
        assert!(i64::try_from(huge).is_err());
        assert!(i64::try_from(60u64).unwrap().checked_mul(1_000_000_000).is_some());
    }

    // --- timers waitable (Windows) --------------------------------------------

    #[cfg(target_os = "windows")]
    #[test]
    fn due_ticks_are_relative_100ns_units() {
        use super::windows::due_ticks;
        assert_eq!(due_ticks(1), -10_000_000);
        assert_eq!(due_ticks(5), -50_000_000);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn due_ticks_clamp_zero_and_saturate() {
        use super::windows::due_ticks;
        assert_eq!(due_ticks(0), -1);
        assert_eq!(due_ticks(u64::MAX), -i64::MAX);
    }
}
