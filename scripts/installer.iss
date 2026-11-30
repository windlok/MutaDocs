; MutaDocs Windows Installer (Inno Setup)
; Derleme: ISCC.exe MutaDocs.iss
; Kaynak: dist\win-x64\

#define MyAppName "MutaDocs"
#define MyAppVersion "0.1.0"
#define MyAppPublisher "MutaLabs"
#define MyAppURL "https://mutadocs.example"
#define MyAppExeName "MutaDocs.exe"

[Setup]
AppId={{8F3A2B1C-4D5E-6F7A-8B9C-0D1E2F3A4B5C}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
AllowNoIcons=yes
LicenseFile=..\LICENSE-MIT
OutputDir=..\dist
OutputBaseFilename=MutaDocs-{#MyAppVersion}-win-x64-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Languages]
Name: "turkish"; MessagesFile: "compiler:Languages\Turkish.isl"

[Tasks]
Name: "desktopicon"; Description: "Masaüstü kısayolu oluştur"; GroupDescription: "Ek görevler:"; Flags: unchecked
Name: "quicklaunchicon"; Description: "Hızlı başlat çubuğuna ekle"; GroupDescription: "Ek görevler:"; Flags: unchecked; OnlyBelowVersion: 6.1; Check: not IsAdminInstallMode

[Files]
Source: "..\dist\win-x64\MutaDocs.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\win-x64\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\win-x64\CHANGELOG.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\win-x64\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\win-x64\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\win-x64\THIRD-PARTY-NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\win-x64\docs\third-party\fonts\*"; DestDir: "{app}\docs\third-party\fonts"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{group}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon
Name: "{userappdata}\Microsoft\Internet Explorer\Quick Launch\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: quicklaunchicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent
