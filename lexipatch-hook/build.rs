use std::env;
use std::fs;
use std::path::PathBuf;

// Complete official Windows x64 export tables for supported proxy targets:
// - msimg32.dll (5 exports)
// - version.dll (17 exports)
// - winmm.dll (180 named exports + ordinal 2 alias)
const EXPORTS: &[&str] = &[
    // msimg32.dll
    "AlphaBlend",
    "DllInitialize",
    "GradientFill",
    "TransparentBlt",
    "vSetDdrawflag",
    // version.dll
    "GetFileVersionInfoA",
    "GetFileVersionInfoByHandle",
    "GetFileVersionInfoExA",
    "GetFileVersionInfoExW",
    "GetFileVersionInfoSizeA",
    "GetFileVersionInfoSizeExA",
    "GetFileVersionInfoSizeExW",
    "GetFileVersionInfoSizeW",
    "GetFileVersionInfoW",
    "VerFindFileA",
    "VerFindFileW",
    "VerInstallFileA",
    "VerInstallFileW",
    "VerLanguageNameA",
    "VerLanguageNameW",
    "VerQueryValueA",
    "VerQueryValueW",
    // winmm.dll
    "CloseDriver",
    "DefDriverProc",
    "DriverCallback",
    "DrvGetModuleHandle",
    "GetDriverModuleHandle",
    "OpenDriver",
    "PlaySound",
    "PlaySoundA",
    "PlaySoundW",
    "SendDriverMessage",
    "WOWAppExit",
    "auxGetDevCapsA",
    "auxGetDevCapsW",
    "auxGetNumDevs",
    "auxGetVolume",
    "auxOutMessage",
    "auxSetVolume",
    "joyConfigChanged",
    "joyGetDevCapsA",
    "joyGetDevCapsW",
    "joyGetNumDevs",
    "joyGetPos",
    "joyGetPosEx",
    "joyGetThreshold",
    "joyReleaseCapture",
    "joySetCapture",
    "joySetThreshold",
    "mciDriverNotify",
    "mciDriverYield",
    "mciExecute",
    "mciFreeCommandResource",
    "mciGetCreatorTask",
    "mciGetDeviceIDA",
    "mciGetDeviceIDFromElementIDA",
    "mciGetDeviceIDFromElementIDW",
    "mciGetDeviceIDW",
    "mciGetDriverData",
    "mciGetErrorStringA",
    "mciGetErrorStringW",
    "mciGetYieldProc",
    "mciLoadCommandResource",
    "mciSendCommandA",
    "mciSendCommandW",
    "mciSendStringA",
    "mciSendStringW",
    "mciSetDriverData",
    "mciSetYieldProc",
    "midiConnect",
    "midiDisconnect",
    "midiInAddBuffer",
    "midiInClose",
    "midiInGetDevCapsA",
    "midiInGetDevCapsW",
    "midiInGetErrorTextA",
    "midiInGetErrorTextW",
    "midiInGetID",
    "midiInGetNumDevs",
    "midiInMessage",
    "midiInOpen",
    "midiInPrepareHeader",
    "midiInReset",
    "midiInStart",
    "midiInStop",
    "midiInUnprepareHeader",
    "midiOutCacheDrumPatches",
    "midiOutCachePatches",
    "midiOutClose",
    "midiOutGetDevCapsA",
    "midiOutGetDevCapsW",
    "midiOutGetErrorTextA",
    "midiOutGetErrorTextW",
    "midiOutGetID",
    "midiOutGetNumDevs",
    "midiOutGetVolume",
    "midiOutLongMsg",
    "midiOutMessage",
    "midiOutOpen",
    "midiOutPrepareHeader",
    "midiOutReset",
    "midiOutSetVolume",
    "midiOutShortMsg",
    "midiOutUnprepareHeader",
    "midiStreamClose",
    "midiStreamOpen",
    "midiStreamOut",
    "midiStreamPause",
    "midiStreamPosition",
    "midiStreamProperty",
    "midiStreamRestart",
    "midiStreamStop",
    "mixerClose",
    "mixerGetControlDetailsA",
    "mixerGetControlDetailsW",
    "mixerGetDevCapsA",
    "mixerGetDevCapsW",
    "mixerGetID",
    "mixerGetLineControlsA",
    "mixerGetLineControlsW",
    "mixerGetLineInfoA",
    "mixerGetLineInfoW",
    "mixerGetNumDevs",
    "mixerMessage",
    "mixerOpen",
    "mixerSetControlDetails",
    "mmDrvInstall",
    "mmGetCurrentTask",
    "mmTaskBlock",
    "mmTaskCreate",
    "mmTaskSignal",
    "mmTaskYield",
    "mmioAdvance",
    "mmioAscend",
    "mmioClose",
    "mmioCreateChunk",
    "mmioDescend",
    "mmioFlush",
    "mmioGetInfo",
    "mmioInstallIOProcA",
    "mmioInstallIOProcW",
    "mmioOpenA",
    "mmioOpenW",
    "mmioRead",
    "mmioRenameA",
    "mmioRenameW",
    "mmioSeek",
    "mmioSendMessage",
    "mmioSetBuffer",
    "mmioSetInfo",
    "mmioStringToFOURCCA",
    "mmioStringToFOURCCW",
    "mmioWrite",
    "mmsystemGetVersion",
    "sndPlaySoundA",
    "sndPlaySoundW",
    "timeBeginPeriod",
    "timeEndPeriod",
    "timeGetDevCaps",
    "timeGetSystemTime",
    "timeGetTime",
    "timeKillEvent",
    "timeSetEvent",
    "waveInAddBuffer",
    "waveInClose",
    "waveInGetDevCapsA",
    "waveInGetDevCapsW",
    "waveInGetErrorTextA",
    "waveInGetErrorTextW",
    "waveInGetID",
    "waveInGetNumDevs",
    "waveInGetPosition",
    "waveInMessage",
    "waveInOpen",
    "waveInPrepareHeader",
    "waveInReset",
    "waveInStart",
    "waveInStop",
    "waveInUnprepareHeader",
    "waveOutBreakLoop",
    "waveOutClose",
    "waveOutGetDevCapsA",
    "waveOutGetDevCapsW",
    "waveOutGetErrorTextA",
    "waveOutGetErrorTextW",
    "waveOutGetID",
    "waveOutGetNumDevs",
    "waveOutGetPitch",
    "waveOutGetPlaybackRate",
    "waveOutGetPosition",
    "waveOutGetVolume",
    "waveOutMessage",
    "waveOutOpen",
    "waveOutPause",
    "waveOutPrepareHeader",
    "waveOutReset",
    "waveOutRestart",
    "waveOutSetPitch",
    "waveOutSetPlaybackRate",
    "waveOutSetVolume",
    "waveOutUnprepareHeader",
    "waveOutWrite",
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    if target_os != "windows" || (target_arch != "x86_64" && target_arch != "x86") {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
    let count = EXPORTS.len();

    let mut code = String::new();
    code.push_str(&format!("pub const EXPORT_COUNT: usize = {count};\n"));
    code.push_str(&format!(
        "pub static EXPORT_NAMES: [&[u8]; {count}] = [\n"
    ));
    for name in EXPORTS {
        code.push_str(&format!("    b\"{name}\\0\",\n"));
    }
    code.push_str("];\n\n");

    code.push_str("core::arch::global_asm!(\n");
    if target_arch == "x86_64" {
        emit_x64_stubs(&mut code);
    } else {
        emit_x86_stubs(&mut code);
    }
    code.push_str(");\n");

    fs::write(out_dir.join("proxy_exports.rs"), code).expect("failed to write proxy_exports.rs");

    for name in EXPORTS {
        if *name == "DllInitialize" {
            println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name},PRIVATE");
        } else {
            println!("cargo:rustc-cdylib-link-arg=/EXPORT:{name}");
        }
    }
}

fn emit_x64_stubs(code: &mut String) {
    for (idx, name) in EXPORTS.iter().enumerate() {
        let offset = idx * 8;
        code.push_str(&format!("    \".globl {name}\",\n"));
        code.push_str(&format!("    \"{name}:\",\n"));
        code.push_str("    \"lea rax, [rip + LEXIPATCH_PROXY_SLOTS]\",\n");
        if offset == 0 {
            code.push_str("    \"mov rax, qword ptr [rax]\",\n");
        } else {
            code.push_str(&format!("    \"mov rax, qword ptr [rax + {offset}]\",\n"));
        }
        code.push_str("    \"test rax, rax\",\n");
        code.push_str(&format!("    \"jz .L_slow_{idx}\",\n"));
        code.push_str("    \"jmp rax\",\n");
        code.push_str(&format!("    \".L_slow_{idx}:\",\n"));
        code.push_str("    \"push rcx\",\n");
        code.push_str("    \"push rdx\",\n");
        code.push_str("    \"push r8\",\n");
        code.push_str("    \"push r9\",\n");
        code.push_str("    \"sub rsp, 104\",\n");
        code.push_str("    \"movdqu xmmword ptr [rsp + 32], xmm0\",\n");
        code.push_str("    \"movdqu xmmword ptr [rsp + 48], xmm1\",\n");
        code.push_str("    \"movdqu xmmword ptr [rsp + 64], xmm2\",\n");
        code.push_str("    \"movdqu xmmword ptr [rsp + 80], xmm3\",\n");
        code.push_str(&format!("    \"mov ecx, {idx}\",\n"));
        code.push_str("    \"call lexipatch_resolve_export\",\n");
        code.push_str("    \"movdqu xmm0, xmmword ptr [rsp + 32]\",\n");
        code.push_str("    \"movdqu xmm1, xmmword ptr [rsp + 48]\",\n");
        code.push_str("    \"movdqu xmm2, xmmword ptr [rsp + 64]\",\n");
        code.push_str("    \"movdqu xmm3, xmmword ptr [rsp + 80]\",\n");
        code.push_str("    \"add rsp, 104\",\n");
        code.push_str("    \"pop r9\",\n");
        code.push_str("    \"pop r8\",\n");
        code.push_str("    \"pop rdx\",\n");
        code.push_str("    \"pop rcx\",\n");
        code.push_str("    \"test rax, rax\",\n");
        code.push_str(&format!("    \"jz .L_null_{idx}\",\n"));
        code.push_str("    \"jmp rax\",\n");
        code.push_str(&format!("    \".L_null_{idx}:\",\n"));
        code.push_str("    \"xor eax, eax\",\n");
        code.push_str("    \"ret\",\n");
    }
}

fn emit_x86_stubs(code: &mut String) {
    for (idx, name) in EXPORTS.iter().enumerate() {
        let offset = idx * 4;
        code.push_str(&format!("    \".globl _{name}\",\n"));
        code.push_str(&format!("    \"_{name}:\",\n"));
        code.push_str(&format!(
            "    \"mov eax, dword ptr [_LEXIPATCH_PROXY_SLOTS + {offset}]\",\n"
        ));
        code.push_str("    \"test eax, eax\",\n");
        code.push_str(&format!("    \"jz .L_slow_{idx}\",\n"));
        code.push_str("    \"jmp eax\",\n");
        code.push_str(&format!("    \".L_slow_{idx}:\",\n"));
        code.push_str("    \"push ecx\",\n");
        code.push_str("    \"push edx\",\n");
        code.push_str(&format!("    \"push {idx}\",\n"));
        code.push_str("    \"call _lexipatch_resolve_export\",\n");
        code.push_str("    \"add esp, 4\",\n");
        code.push_str("    \"pop edx\",\n");
        code.push_str("    \"pop ecx\",\n");
        code.push_str("    \"test eax, eax\",\n");
        code.push_str(&format!("    \"jz .L_null_{idx}\",\n"));
        code.push_str("    \"jmp eax\",\n");
        code.push_str(&format!("    \".L_null_{idx}:\",\n"));
        code.push_str("    \"xor eax, eax\",\n");
        code.push_str("    \"ret\",\n");
    }
}
