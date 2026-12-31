; Só para o usuário, sem pedir administrador: assim o app consegue se atualizar sozinho, trocando o próprio .exe.
[Setup]
AppId={{6E0B1E0C-5C57-4C57-9D0B-CE43E0C0DE01}
AppName=Cerne Code BUI
AppVersion={#Versao}
AppPublisher=Cerne Code
AppPublisherURL=https://github.com/RuvianFabrin/cerne-code-bui
DefaultDirName={localappdata}\Programs\Cerne Code BUI
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
SetupIconFile=..\icone.ico
UninstallDisplayIcon={app}\cerne-code-bui.exe
OutputDir=..\..\target\pacotes
OutputBaseFilename=cerne-code-bui-{#Versao}-windows-x64-instalador
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes

[Languages]
Name: "pt"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "..\..\target\release\cerne-code-bui.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Cerne Code BUI"; Filename: "{app}\cerne-code-bui.exe"
Name: "{autodesktop}\Cerne Code BUI"; Filename: "{app}\cerne-code-bui.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\cerne-code-bui.exe"; Description: "{cm:LaunchProgram,Cerne Code BUI}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
Type: files; Name: "{app}\cerne-code-bui.exe.velho"
