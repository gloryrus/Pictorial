Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "x64.nsh"
!include "LogicLib.nsh"

!ifndef VERSION
  !define VERSION "0.2.0"
!endif
!ifndef VERSION_WITH_BUILD
  !define VERSION_WITH_BUILD "0.2.0.0"
!endif
!ifndef EXE_PATH
  !define EXE_PATH "..\target\release\Pictorial.exe"
!endif
!ifndef ICON_PATH
  !define ICON_PATH "..\assets\icon.ico"
!endif
!ifndef OUT_FILE
  !define OUT_FILE "..\target\release\Pictorial_${VERSION}_x64-setup.exe"
!endif

!define PRODUCTNAME "Pictorial"
!define MANUFACTURER "farika"
!define MAINBINARYNAME "Pictorial"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${PRODUCTNAME}"
!define MANUPRODUCTKEY "Software\${MANUFACTURER}\${PRODUCTNAME}"
!define STARTMENUFOLDER "Pictorial"

!define SHCNE_ASSOCCHANGED 0x08000000
!define SHCNF_FLUSH        0x1000

Name "${PRODUCTNAME} ${VERSION}"
OutFile "${OUT_FILE}"
InstallDir "$PROGRAMFILES64\${PRODUCTNAME}"
InstallDirRegKey HKLM "${MANUPRODUCTKEY}" ""
RequestExecutionLevel admin
BrandingText "${PRODUCTNAME}"

VIProductVersion "${VERSION_WITH_BUILD}"
VIAddVersionKey "ProductName" "${PRODUCTNAME}"
VIAddVersionKey "FileDescription" "${PRODUCTNAME} Setup"
VIAddVersionKey "CompanyName" "${MANUFACTURER}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"

!define MUI_ICON "${ICON_PATH}"
!define MUI_UNICON "${ICON_PATH}"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_NOAUTOCLOSE
!define MUI_FINISHPAGE_RUN "$INSTDIR\${MAINBINARYNAME}.exe"
!define MUI_FINISHPAGE_SHOWREADME ""
!define MUI_FINISHPAGE_SHOWREADME_TEXT "$(CreateDesktopShortcut)"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION CreateDesktopShortcut

Var StartMenuFolder

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!define MUI_STARTMENUPAGE_DEFAULTFOLDER "${STARTMENUFOLDER}"
!define MUI_STARTMENUPAGE_REGISTRY_ROOT "HKLM"
!define MUI_STARTMENUPAGE_REGISTRY_KEY "${MANUPRODUCTKEY}"
!define MUI_STARTMENUPAGE_REGISTRY_VALUENAME "StartMenuFolder"
!insertmacro MUI_PAGE_STARTMENU Application $StartMenuFolder
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "Russian"
!insertmacro MUI_LANGUAGE "English"

LangString CreateDesktopShortcut ${LANG_RUSSIAN} "Создать ярлык на рабочем столе"
LangString CreateDesktopShortcut ${LANG_ENGLISH} "Create Desktop shortcut"

!macro APP_ASSOCIATE EXT FILECLASS DESCRIPTION
  ReadRegStr $R0 HKLM "Software\Classes\.${EXT}" ""
  ${If} $R0 != ""
  ${AndIf} $R0 != "${FILECLASS}"
    WriteRegStr HKLM "Software\Classes\.${EXT}" "${FILECLASS}_backup" "$R0"
  ${EndIf}
  WriteRegStr HKLM "Software\Classes\.${EXT}" "" "${FILECLASS}"
  WriteRegStr HKLM "Software\Classes\.${EXT}\OpenWithProgids" "${FILECLASS}" ""

  WriteRegStr HKLM "Software\Classes\${FILECLASS}" "" "${DESCRIPTION}"
  WriteRegStr HKLM "Software\Classes\${FILECLASS}\DefaultIcon" "" "$INSTDIR\${MAINBINARYNAME}.exe,0"
  WriteRegStr HKLM "Software\Classes\${FILECLASS}\shell" "" "open"
  WriteRegStr HKLM "Software\Classes\${FILECLASS}\shell\open" "" "Open with ${PRODUCTNAME}"
  WriteRegStr HKLM "Software\Classes\${FILECLASS}\shell\open\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'
!macroend

!macro APP_UNASSOCIATE EXT FILECLASS
  ReadRegStr $R0 HKLM "Software\Classes\.${EXT}" "${FILECLASS}_backup"
  ReadRegStr $R1 HKLM "Software\Classes\.${EXT}" ""
  ${If} $R1 == "${FILECLASS}"
    ${If} $R0 != ""
      WriteRegStr HKLM "Software\Classes\.${EXT}" "" "$R0"
    ${Else}
      DeleteRegValue HKLM "Software\Classes\.${EXT}" ""
    ${EndIf}
  ${EndIf}
  DeleteRegValue HKLM "Software\Classes\.${EXT}" "${FILECLASS}_backup"
  DeleteRegValue HKLM "Software\Classes\.${EXT}\OpenWithProgids" "${FILECLASS}"
!macroend

!macro UPDATE_FILE_ASSOC
  System::Call "shell32::SHChangeNotify(i ${SHCNE_ASSOCCHANGED}, i ${SHCNF_FLUSH}, p 0, p 0)"
!macroend

Function .onInit
  SetShellVarContext all
  ${If} ${RunningX64}
    SetRegView 64
  ${EndIf}
FunctionEnd

Function CreateDesktopShortcut
  CreateShortCut "$DESKTOP\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe" "" "$INSTDIR\${MAINBINARYNAME}.exe" 0
FunctionEnd

Section "Install"
  SetShellVarContext all
  ${If} ${RunningX64}
    SetRegView 64
  ${EndIf}

  ; Close running instance before replacing binary
  nsExec::ExecToLog 'taskkill /F /IM "${MAINBINARYNAME}.exe"'

  SetOutPath "$INSTDIR"
  File "${EXE_PATH}"

  ; Register file associations (10 image + 13 video formats)
  !insertmacro APP_ASSOCIATE "jpg"  "Pictorial Image" "Изображение"
  !insertmacro APP_ASSOCIATE "jpeg" "Pictorial Image" "Изображение"
  !insertmacro APP_ASSOCIATE "png"  "Pictorial Image" "Изображение"
  !insertmacro APP_ASSOCIATE "gif"  "Pictorial Image" "Изображение"
  !insertmacro APP_ASSOCIATE "bmp"  "Pictorial Image" "Изображение"
  !insertmacro APP_ASSOCIATE "webp" "Pictorial Image" "Изображение"
  !insertmacro APP_ASSOCIATE "avif" "Pictorial Image" "Изображение"
  !insertmacro APP_ASSOCIATE "tif"  "Pictorial Image" "Изображение"
  !insertmacro APP_ASSOCIATE "tiff" "Pictorial Image" "Изображение"
  !insertmacro APP_ASSOCIATE "svg"  "Pictorial Image" "Изображение"

  !insertmacro APP_ASSOCIATE "mp4"  "Pictorial Video" "Видео"
  !insertmacro APP_ASSOCIATE "m4v"  "Pictorial Video" "Видео"
  !insertmacro APP_ASSOCIATE "webm" "Pictorial Video" "Видео"
  !insertmacro APP_ASSOCIATE "mov"  "Pictorial Video" "Видео"
  !insertmacro APP_ASSOCIATE "mkv"  "Pictorial Video" "Видео"
  !insertmacro APP_ASSOCIATE "avi"  "Pictorial Video" "Видео"
  !insertmacro APP_ASSOCIATE "wmv"  "Pictorial Video" "Видео"
  !insertmacro APP_ASSOCIATE "mpg"  "Pictorial Video" "Видео"
  !insertmacro APP_ASSOCIATE "mpeg" "Pictorial Video" "Видео"
  !insertmacro APP_ASSOCIATE "ogv"  "Pictorial Video" "Видео"
  !insertmacro APP_ASSOCIATE "3gp"  "Pictorial Video" "Видео"
  !insertmacro APP_ASSOCIATE "ts"   "Pictorial Video" "Видео"
  !insertmacro APP_ASSOCIATE "m2ts" "Pictorial Video" "Видео"

  WriteRegStr HKLM "Software\Classes\Applications\${MAINBINARYNAME}.exe" "FriendlyAppName" "${PRODUCTNAME}"
  WriteRegStr HKLM "Software\Classes\Applications\${MAINBINARYNAME}.exe\shell\open\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'
  !insertmacro UPDATE_FILE_ASSOC

  WriteUninstaller "$INSTDIR\uninstall.exe"

  WriteRegStr HKLM "${MANUPRODUCTKEY}" "" "$INSTDIR"
  WriteRegStr HKLM "${UNINSTKEY}" "DisplayName" "${PRODUCTNAME}"
  WriteRegStr HKLM "${UNINSTKEY}" "DisplayIcon" '"$INSTDIR\${MAINBINARYNAME}.exe"'
  WriteRegStr HKLM "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINSTKEY}" "Publisher" "${MANUFACTURER}"
  WriteRegStr HKLM "${UNINSTKEY}" "InstallLocation" '"$INSTDIR"'
  WriteRegStr HKLM "${UNINSTKEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKLM "${UNINSTKEY}" "MainBinaryName" "${MAINBINARYNAME}.exe"
  WriteRegDWORD HKLM "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINSTKEY}" "NoRepair" 1

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKLM "${UNINSTKEY}" "EstimatedSize" "$0"

  !insertmacro MUI_STARTMENU_WRITE_BEGIN Application
    CreateDirectory "$SMPROGRAMS\$StartMenuFolder"
    CreateShortCut "$SMPROGRAMS\$StartMenuFolder\${PRODUCTNAME}.lnk" "$INSTDIR\${MAINBINARYNAME}.exe" "" "$INSTDIR\${MAINBINARYNAME}.exe" 0
    CreateShortCut "$SMPROGRAMS\$StartMenuFolder\Uninstall ${PRODUCTNAME}.lnk" "$INSTDIR\uninstall.exe"
  !insertmacro MUI_STARTMENU_WRITE_END
SectionEnd

Function un.onInit
  SetShellVarContext all
  ${If} ${RunningX64}
    SetRegView 64
  ${EndIf}
FunctionEnd

Section "Uninstall"
  SetShellVarContext all
  ${If} ${RunningX64}
    SetRegView 64
  ${EndIf}

  nsExec::ExecToLog 'taskkill /F /IM "${MAINBINARYNAME}.exe"'

  Delete "$INSTDIR\${MAINBINARYNAME}.exe"
  Delete "$INSTDIR\uninstall.exe"

  !insertmacro APP_UNASSOCIATE "jpg"  "Pictorial Image"
  !insertmacro APP_UNASSOCIATE "jpeg" "Pictorial Image"
  !insertmacro APP_UNASSOCIATE "png"  "Pictorial Image"
  !insertmacro APP_UNASSOCIATE "gif"  "Pictorial Image"
  !insertmacro APP_UNASSOCIATE "bmp"  "Pictorial Image"
  !insertmacro APP_UNASSOCIATE "webp" "Pictorial Image"
  !insertmacro APP_UNASSOCIATE "avif" "Pictorial Image"
  !insertmacro APP_UNASSOCIATE "tif"  "Pictorial Image"
  !insertmacro APP_UNASSOCIATE "tiff" "Pictorial Image"
  !insertmacro APP_UNASSOCIATE "svg"  "Pictorial Image"

  !insertmacro APP_UNASSOCIATE "mp4"  "Pictorial Video"
  !insertmacro APP_UNASSOCIATE "m4v"  "Pictorial Video"
  !insertmacro APP_UNASSOCIATE "webm" "Pictorial Video"
  !insertmacro APP_UNASSOCIATE "mov"  "Pictorial Video"
  !insertmacro APP_UNASSOCIATE "mkv"  "Pictorial Video"
  !insertmacro APP_UNASSOCIATE "avi"  "Pictorial Video"
  !insertmacro APP_UNASSOCIATE "wmv"  "Pictorial Video"
  !insertmacro APP_UNASSOCIATE "mpg"  "Pictorial Video"
  !insertmacro APP_UNASSOCIATE "mpeg" "Pictorial Video"
  !insertmacro APP_UNASSOCIATE "ogv"  "Pictorial Video"
  !insertmacro APP_UNASSOCIATE "3gp"  "Pictorial Video"
  !insertmacro APP_UNASSOCIATE "ts"   "Pictorial Video"
  !insertmacro APP_UNASSOCIATE "m2ts" "Pictorial Video"

  DeleteRegKey HKLM "Software\Classes\Pictorial Image"
  DeleteRegKey HKLM "Software\Classes\Pictorial Video"
  DeleteRegKey HKLM "Software\Classes\Applications\${MAINBINARYNAME}.exe"
  !insertmacro UPDATE_FILE_ASSOC

  !insertmacro MUI_STARTMENU_GETFOLDER Application $StartMenuFolder
  Delete "$SMPROGRAMS\$StartMenuFolder\${PRODUCTNAME}.lnk"
  Delete "$SMPROGRAMS\$StartMenuFolder\Uninstall ${PRODUCTNAME}.lnk"
  RMDir "$SMPROGRAMS\$StartMenuFolder"
  Delete "$DESKTOP\${PRODUCTNAME}.lnk"

  DeleteRegKey HKLM "${UNINSTKEY}"
  DeleteRegKey HKLM "${MANUPRODUCTKEY}"

  SetOutPath "$TEMP"
  RMDir /r /REBOOTOK "$INSTDIR"
SectionEnd
