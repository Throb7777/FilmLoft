import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, "..");
const installerPath = process.argv[2]
  ? path.resolve(process.argv[2])
  : path.join(repoRoot, "src-tauri", "target", "release", "nsis", "x64", "installer.nsi");

const marker = "; FilmLoft player options patch";
const iconMarker = "; FilmLoft icon entries patch";
const iconUpgradeMarker = "; FilmLoft upgrade uninstall shortcut patch";

function replaceOnce(source, pattern, replacement, label) {
  const next = typeof pattern === "string"
    ? source.replace(pattern, replacement)
    : source.replace(pattern, replacement);
  if (next === source) {
    throw new Error(`Cannot patch NSIS installer: missing ${label}.`);
  }
  return next;
}

let script = fs.readFileSync(installerPath, "utf8");

if (!script.includes(marker)) {
  if (!script.includes("!include nsDialogs.nsh")) {
    script = replaceOnce(
      script,
      /^!include "StrFunc\.nsh"\r?$/m,
      '!include "StrFunc.nsh"\n!include nsDialogs.nsh',
      "StrFunc include line",
    );
  }

  script = replaceOnce(
    script,
    /^Var OldMainBinaryName\r?$/m,
    `Var OldMainBinaryName
${marker}
Var PlayerInstallChoice
Var PlayerOptionNone
Var PlayerOptionPotPlayer
Var PlayerOptionVlc`,
    "variable block",
  );

  script = replaceOnce(
    script,
    /^!insertmacro MUI_PAGE_INSTFILES\r?$/m,
    `Page custom PlayerOptionsShow PlayerOptionsLeave

!insertmacro MUI_PAGE_INSTFILES`,
    "install files page",
  );

  const playerFunctions = `${marker}
Function PlayerOptionsShow
  \${If} \${Silent}
    Abort
  \${EndIf}
  \${If} $PassiveMode = 1
    Abort
  \${EndIf}
  \${If} $UpdateMode = 1
    Abort
  \${EndIf}

  !insertmacro MUI_HEADER_TEXT "播放器设置" "选择是否随影阁 FilmLoft 安装外部播放器。"
  nsDialogs::Create 1018
  Pop $0
  \${If} $0 == error
    Abort
  \${EndIf}

  \${NSD_CreateLabel} 0u 0u 100% 24u "影阁 FilmLoft 可以调用外部播放器播放本地影片。第三方播放器安装器将从官方 HTTPS 地址下载；也可以跳过，稍后在软件中配置。"
  Pop $0

  \${NSD_CreateRadioButton} 0u 36u 100% 12u "不安装播放器，稍后在软件中配置"
  Pop $PlayerOptionNone
  \${NSD_Check} $PlayerOptionNone

  \${NSD_CreateRadioButton} 0u 58u 100% 12u "下载并安装 PotPlayer 64-bit（推荐）"
  Pop $PlayerOptionPotPlayer

  \${NSD_CreateRadioButton} 0u 80u 100% 12u "下载并安装 VLC 64-bit"
  Pop $PlayerOptionVlc

  \${NSD_CreateLabel} 0u 106u 100% 24u "mpv 没有稳定的官方 Windows 安装器；如需使用 mpv，请安装后在设置页选择或下载。"
  Pop $0

  nsDialogs::Show
FunctionEnd

Function PlayerOptionsLeave
  StrCpy $PlayerInstallChoice "none"
  \${NSD_GetState} $PlayerOptionPotPlayer $0
  \${If} $0 == 1
    StrCpy $PlayerInstallChoice "potplayer"
  \${EndIf}
  \${NSD_GetState} $PlayerOptionVlc $0
  \${If} $0 == 1
    StrCpy $PlayerInstallChoice "vlc"
  \${EndIf}
FunctionEnd

Function InstallSelectedPlayer
  \${If} $PlayerInstallChoice == "potplayer"
    DetailPrint "正在下载 PotPlayer 安装器..."
    Delete "$TEMP\\FilmLoft-PotPlayerSetup64.exe"
    NSISdl::download "https://t1.daumcdn.net/potplayer/PotPlayer/Version/Latest/PotPlayerSetup64.exe" "$TEMP\\FilmLoft-PotPlayerSetup64.exe"
    Pop $0
    \${If} $0 == "success"
      DetailPrint "正在启动 PotPlayer 安装器..."
      ExecWait '"$TEMP\\FilmLoft-PotPlayerSetup64.exe"' $1
      DetailPrint "PotPlayer 安装器已结束，退出代码：$1"
    \${Else}
      MessageBox MB_ICONEXCLAMATION "PotPlayer 安装器下载失败：$0$\\n可以稍后在影阁 FilmLoft 的设置页中配置播放器。"
    \${EndIf}
  \${ElseIf} $PlayerInstallChoice == "vlc"
    DetailPrint "正在下载 VLC 安装器..."
    Delete "$TEMP\\FilmLoft-VLCSetup64.exe"
    NSISdl::download "https://get.videolan.org/vlc/3.0.23/win64/vlc-3.0.23-win64.exe" "$TEMP\\FilmLoft-VLCSetup64.exe"
    Pop $0
    \${If} $0 == "success"
      DetailPrint "正在启动 VLC 安装器..."
      ExecWait '"$TEMP\\FilmLoft-VLCSetup64.exe"' $1
      DetailPrint "VLC 安装器已结束，退出代码：$1"
    \${Else}
      MessageBox MB_ICONEXCLAMATION "VLC 安装器下载失败：$0$\\n可以稍后在影阁 FilmLoft 的设置页中配置播放器。"
    \${EndIf}
  \${EndIf}
FunctionEnd

Section EarlyChecks`;

  script = replaceOnce(script, /^Section EarlyChecks\r?$/m, playerFunctions, "EarlyChecks section");

  script = replaceOnce(
    script,
    /^  !ifmacrodef NSIS_HOOK_POSTINSTALL\r?$/m,
    `  Call InstallSelectedPlayer

  !ifmacrodef NSIS_HOOK_POSTINSTALL`,
    "post-install hook block",
  );
} else {
  console.log("NSIS player options patch already present.");
}

if (!script.includes(iconMarker)) {
  script = replaceOnce(
    script,
    `  WriteRegStr SHCTX "\${UNINSTKEY}" "DisplayIcon" "$\\"$INSTDIR\\\${MAINBINARYNAME}.exe$\\""`,
    `  ${iconMarker}
  WriteRegStr SHCTX "\${UNINSTKEY}" "DisplayIcon" "$\\"$INSTDIR\\uninstall.exe$\\""`,
    "uninstall registry icon",
  );

  script = replaceOnce(
    script,
    `      Delete "$SMPROGRAMS\\$AppStartMenuFolder\\\${PRODUCTNAME}.lnk"`,
    `      Delete "$SMPROGRAMS\\$AppStartMenuFolder\\\${PRODUCTNAME}.lnk"
      Delete "$SMPROGRAMS\\$AppStartMenuFolder\\卸载 \${PRODUCTNAME}.lnk"
      Delete "$SMPROGRAMS\\$AppStartMenuFolder\\Uninstall 影阁 FilmLoft.lnk"`,
    "start menu uninstall shortcut cleanup",
  );

  script = replaceOnce(
    script,
    `    CreateShortcut "$SMPROGRAMS\\$AppStartMenuFolder\\\${PRODUCTNAME}.lnk" "$INSTDIR\\\${MAINBINARYNAME}.exe"`,
    `    CreateShortcut "$SMPROGRAMS\\$AppStartMenuFolder\\\${PRODUCTNAME}.lnk" "$INSTDIR\\\${MAINBINARYNAME}.exe"
    Delete "$SMPROGRAMS\\$AppStartMenuFolder\\卸载 \${PRODUCTNAME}.lnk"
    Delete "$SMPROGRAMS\\$AppStartMenuFolder\\Uninstall 影阁 FilmLoft.lnk"
    CreateShortcut "$SMPROGRAMS\\$AppStartMenuFolder\\Uninstall 影阁 FilmLoft.lnk" "$INSTDIR\\uninstall.exe"`,
    "start menu uninstall shortcut",
  );
} else {
  console.log("NSIS icon entries patch already present.");
}

if (!script.includes(iconUpgradeMarker)) {
  script = replaceOnce(
    script,
    `  !insertmacro MUI_STARTMENU_WRITE_END`,
    `  !insertmacro MUI_STARTMENU_WRITE_END
  ${iconUpgradeMarker}
  !if "\${STARTMENUFOLDER}" != ""
    CreateDirectory "$SMPROGRAMS\\影阁 FilmLoft"
    Delete "$SMPROGRAMS\\\${STARTMENUFOLDER}\\卸载 \${PRODUCTNAME}.lnk"
    Delete "$SMPROGRAMS\\影阁 FilmLoft\\Uninstall 影阁 FilmLoft.lnk"
    CreateShortcut "$SMPROGRAMS\\影阁 FilmLoft\\Uninstall 影阁 FilmLoft.lnk" "$INSTDIR\\uninstall.exe"
  !endif`,
    "update-mode uninstall shortcut",
  );
} else {
  console.log("NSIS upgrade uninstall shortcut patch already present.");
}

fs.writeFileSync(installerPath, script, "utf8");
console.log(`Patched NSIS installer: ${installerPath}`);
