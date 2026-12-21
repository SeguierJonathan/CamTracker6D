; Installateur Windows (Inno Setup 6.3 ou plus). Fabriqué par GitHub :
; iscc /DVersion=0.1.0 /DSource=<dossier préparé> /DOutput=<dossier de sortie> camtracker6d.iss

[Setup]
AppId={{7B0E6D0C-3C0B-4C55-9C57-6D3F1B8A6D21}
AppName=CamTracker6D
AppVersion={#Version}
AppVerName=CamTracker6D {#Version}
AppPublisher=SeguierJonathan
AppPublisherURL=https://github.com/SeguierJonathan/CamTracker6D
DefaultDirName={autopf}\CamTracker6D
DisableProgramGroupPage=yes
; Installation pour l'utilisateur seul : aucun droit administrateur.
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
LicenseFile=..\LICENSE
OutputDir={#Output}
OutputBaseFilename=CamTracker6D-Setup-{#Version}
UninstallDisplayIcon={app}\camtracker6d.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "en"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs

[Icons]
Name: "{autoprograms}\CamTracker6D"; Filename: "{app}\camtracker6d.exe"
Name: "{autodesktop}\CamTracker6D"; Filename: "{app}\camtracker6d.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\camtracker6d.exe"; Description: "{cm:LaunchProgram,CamTracker6D}"; Flags: nowait postinstall skipifsilent

[Code]
{ L'application rétablit le registre en quittant. Si elle a été interrompue brutalement,
  il ne faut pas laisser les jeux chercher des DLL désinstallées. }
procedure ForgetPath(Key: String);
var
  Value, Ours: String;
begin
  Ours := ExpandConstant('{app}') + '\';
  StringChangeEx(Ours, '\', '/', True);
  if RegQueryStringValue(HKCU, Key, 'Path', Value) and (CompareText(Value, Ours) = 0) then
    RegDeleteValue(HKCU, Key, 'Path');
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
begin
  if Step = usPostUninstall then
  begin
    ForgetPath('Software\NaturalPoint\NATURALPOINT\NPClient Location');
    ForgetPath('Software\Freetrack\FreeTrackClient');
  end;
end;