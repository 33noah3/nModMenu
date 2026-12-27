#![allow(non_snake_case, non_camel_case_types, dead_code)]

use std::ffi::c_void;
use std::sync::OnceLock;

pub type BOOL = i32;
pub type DWORD = u32;
pub type WORD = u16;
pub type UINT = u32;
pub type LONG = i32;
pub type WPARAM = usize;
pub type LPARAM = isize;
pub type LRESULT = isize;
pub type HANDLE = *mut c_void;
pub type HMODULE = *mut c_void;
pub type HINSTANCE = *mut c_void;
pub type HWND = *mut c_void;
pub type HHOOK = *mut c_void;
pub type HRAWINPUT = *mut c_void;

pub const DLL_PROCESS_ATTACH: DWORD = 1;
pub const DLL_PROCESS_DETACH: DWORD = 0;

pub const INVALID_HANDLE_VALUE: HANDLE = -1isize as HANDLE;

pub const TH32CS_SNAPMODULE: DWORD = 0x0000_0008;
pub const TH32CS_SNAPMODULE32: DWORD = 0x0000_0010;

pub const MEM_COMMIT: DWORD = 0x0000_1000;
pub const MEM_RESERVE: DWORD = 0x0000_2000;
pub const MEM_FREE: DWORD = 0x0001_0000;

pub const PAGE_READWRITE: DWORD = 0x04;
pub const PAGE_EXECUTE_READ: DWORD = 0x20;
pub const PAGE_EXECUTE_READWRITE: DWORD = 0x40;

pub const WH_GETMESSAGE: i32 = 3;
pub const PM_REMOVE: WPARAM = 0x0001;
pub const WM_NULL: UINT = 0x0000;
pub const WM_INPUT: UINT = 0x00FF;
pub const WM_MOUSEWHEEL: UINT = 0x020A;

pub const RID_INPUT: UINT = 0x1000_0003;
pub const RIM_TYPEMOUSE: DWORD = 0;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RAWINPUTDEVICE {
    pub usUsagePage: WORD,
    pub usUsage: WORD,
    pub dwFlags: DWORD,
    pub hwndTarget: HWND,
}
pub const MOUSE_MOVE_ABSOLUTE: WORD = 0x0001;

// Virtual key codes
pub const VK_SHIFT: i32 = 0x10;
pub const VK_CONTROL: i32 = 0x11;
pub const VK_MENU: i32 = 0x12; // Alt
pub const VK_SPACE: i32 = 0x20;
pub const VK_W: i32 = 0x57;
pub const VK_A: i32 = 0x41;
pub const VK_S: i32 = 0x53;
pub const VK_D: i32 = 0x44;
pub const VK_Q: i32 = 0x51;
pub const VK_E: i32 = 0x45;
pub const VK_C: i32 = 0x43;

// XInput buttons
pub const XINPUT_GAMEPAD_LEFT_THUMB: u16 = 0x0040;
pub const XINPUT_GAMEPAD_LEFT_SHOULDER: u16 = 0x0100;
pub const XINPUT_GAMEPAD_RIGHT_SHOULDER: u16 = 0x0200;

#[repr(C)]
pub struct MODULEENTRY32W {
    pub dwSize: DWORD,
    pub th32ModuleID: DWORD,
    pub th32ProcessID: DWORD,
    pub GlblcntUsage: DWORD,
    pub ProccntUsage: DWORD,
    pub modBaseAddr: *mut u8,
    pub modBaseSize: DWORD,
    pub hModule: HMODULE,
    pub szModule: [u16; 256],
    pub szExePath: [u16; 260],
}

#[repr(C)]
pub struct MEMORY_BASIC_INFORMATION {
    pub BaseAddress: *mut c_void,
    pub AllocationBase: *mut c_void,
    pub AllocationProtect: DWORD,
    pub PartitionId: WORD,
    pub RegionSize: usize,
    pub State: DWORD,
    pub Protect: DWORD,
    pub Type: DWORD,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct POINT {
    pub x: LONG,
    pub y: LONG,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RECT {
    pub left: LONG,
    pub top: LONG,
    pub right: LONG,
    pub bottom: LONG,
}

#[repr(C)]
pub struct MSG {
    pub hwnd: HWND,
    pub message: UINT,
    pub wParam: WPARAM,
    pub lParam: LPARAM,
    pub time: DWORD,
    pub pt: POINT,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RAWINPUTHEADER {
    pub dwType: DWORD,
    pub dwSize: DWORD,
    pub hDevice: HANDLE,
    pub wParam: WPARAM,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RAWMOUSE {
    pub usFlags: WORD,
    pub _pad: WORD,
    pub ulButtons: DWORD,
    pub ulRawButtons: DWORD,
    pub lLastX: LONG,
    pub lLastY: LONG,
    pub ulExtraInformation: DWORD,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RAWINPUT_MOUSE {
    pub header: RAWINPUTHEADER,
    pub mouse: RAWMOUSE,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct XINPUT_GAMEPAD {
    pub wButtons: u16,
    pub bLeftTrigger: u8,
    pub bRightTrigger: u8,
    pub sThumbLX: i16,
    pub sThumbLY: i16,
    pub sThumbRX: i16,
    pub sThumbRY: i16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct XINPUT_STATE {
    pub dwPacketNumber: DWORD,
    pub Gamepad: XINPUT_GAMEPAD,
}

pub type ThreadStartRoutine = unsafe extern "system" fn(*mut c_void) -> DWORD;
pub type HookProc = unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT;

#[link(name = "kernel32")]
unsafe extern "system" {
    pub fn DisableThreadLibraryCalls(hLibModule: HMODULE) -> BOOL;
    pub fn CreateThread(
        lpThreadAttributes: *mut c_void,
        dwStackSize: usize,
        lpStartAddress: ThreadStartRoutine,
        lpParameter: *mut c_void,
        dwCreationFlags: DWORD,
        lpThreadId: *mut DWORD,
    ) -> HANDLE;
    pub fn CloseHandle(hObject: HANDLE) -> BOOL;
    pub fn Sleep(dwMilliseconds: DWORD);
    pub fn GetCurrentProcess() -> HANDLE;
    pub fn GetCurrentProcessId() -> DWORD;
    pub fn GetModuleFileNameW(hModule: HMODULE, lpFilename: *mut u16, nSize: DWORD) -> DWORD;
    pub fn CreateToolhelp32Snapshot(dwFlags: DWORD, th32ProcessID: DWORD) -> HANDLE;
    pub fn Module32FirstW(hSnapshot: HANDLE, lpme: *mut MODULEENTRY32W) -> BOOL;
    pub fn Module32NextW(hSnapshot: HANDLE, lpme: *mut MODULEENTRY32W) -> BOOL;
    pub fn VirtualQuery(
        lpAddress: *const c_void,
        lpBuffer: *mut MEMORY_BASIC_INFORMATION,
        dwLength: usize,
    ) -> usize;
    pub fn VirtualAlloc(
        lpAddress: *mut c_void,
        dwSize: usize,
        flAllocationType: DWORD,
        flProtect: DWORD,
    ) -> *mut c_void;
    pub fn VirtualProtect(
        lpAddress: *mut c_void,
        dwSize: usize,
        flNewProtect: DWORD,
        lpflOldProtect: *mut DWORD,
    ) -> BOOL;
    pub fn FlushInstructionCache(
        hProcess: HANDLE,
        lpBaseAddress: *const c_void,
        dwSize: usize,
    ) -> BOOL;
    pub fn ReadProcessMemory(
        hProcess: HANDLE,
        lpBaseAddress: *const c_void,
        lpBuffer: *mut c_void,
        nSize: usize,
        lpNumberOfBytesRead: *mut usize,
    ) -> BOOL;
    pub fn QueryPerformanceCounter(lpPerformanceCount: *mut i64) -> BOOL;
    pub fn QueryPerformanceFrequency(lpFrequency: *mut i64) -> BOOL;
    pub fn LoadLibraryW(lpLibFileName: *const u16) -> HMODULE;
    pub fn GetProcAddress(hModule: HMODULE, lpProcName: *const u8) -> *const c_void;
    pub fn GetLastError() -> DWORD;
}

#[link(name = "user32")]
unsafe extern "system" {
    pub fn GetAsyncKeyState(vKey: i32) -> i16;
    pub fn GetForegroundWindow() -> HWND;
    pub fn GetWindowThreadProcessId(hWnd: HWND, lpdwProcessId: *mut DWORD) -> DWORD;
    pub fn GetCursorPos(lpPoint: *mut POINT) -> BOOL;
    pub fn GetClipCursor(lpRect: *mut RECT) -> BOOL;
    pub fn SetWindowsHookExW(
        idHook: i32,
        lpfn: HookProc,
        hmod: HINSTANCE,
        dwThreadId: DWORD,
    ) -> HHOOK;
    pub fn UnhookWindowsHookEx(hhk: HHOOK) -> BOOL;
    pub fn DefWindowProcW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub fn CallNextHookEx(hhk: HHOOK, nCode: i32, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    pub fn GetRegisteredRawInputDevices(
        pRawInputDevices: *mut RAWINPUTDEVICE,
        puiNumDevices: *mut UINT,
        cbSize: UINT,
    ) -> UINT;
    pub fn GetRawInputData(
        hRawInput: HRAWINPUT,
        uiCommand: UINT,
        pData: *mut c_void,
        pcbSize: *mut UINT,
        cbSizeHeader: UINT,
    ) -> UINT;
}

type XInputGetStateFn = unsafe extern "system" fn(DWORD, *mut XINPUT_STATE) -> DWORD;

/// Dynamically loads `XInputGetState` from xinput1_4 / xinput1_3 / xinput9_1_0.
pub fn xinput_get_state(user_index: u32) -> Option<XINPUT_STATE> {
    static FN: OnceLock<Option<XInputGetStateFn>> = OnceLock::new();
    let func = *FN.get_or_init(|| {
        const DLLS: &[&str] = &["xinput1_4.dll\0", "xinput1_3.dll\0", "xinput9_1_0.dll\0"];
        for name in DLLS {
            let wide: Vec<u16> = name.encode_utf16().collect();
            let h = unsafe { LoadLibraryW(wide.as_ptr()) };
            if !h.is_null() {
                let proc = unsafe { GetProcAddress(h, b"XInputGetState\0".as_ptr()) };
                if !proc.is_null() {
                    let f: XInputGetStateFn = unsafe { std::mem::transmute(proc) };
                    return Some(f);
                }
            }
        }
        None
    });
    let f = func?;
    let mut state = XINPUT_STATE::default();
    let res = unsafe { f(user_index, &mut state) };
    if res == 0 { Some(state) } else { None }
}

pub fn qpc_now() -> i64 {
    let mut v = 0i64;
    unsafe { QueryPerformanceCounter(&mut v) };
    v
}

pub fn qpc_freq() -> f64 {
    static FREQ: OnceLock<f64> = OnceLock::new();
    *FREQ.get_or_init(|| {
        let mut f = 1i64;
        unsafe { QueryPerformanceFrequency(&mut f) };
        if f > 0 { f as f64 } else { 1.0 }
    })
}

pub fn key_down(vk: i32) -> bool {
    (unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000) != 0
}
