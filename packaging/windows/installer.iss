; txtkit Windows installer (Inno Setup 6). Build it with tools/build_installer.py, which passes
; AppVersion, Arch, Binary, OutDir and UpdateUrl (the same address the About dialog checks).
;
; Silent use: setup.exe /VERYSILENT [/CURRENTUSER] [/DIR=...] [/TASKS="addtopath,openwith,contextmenu"] [/EXT=".md,.log"]

#ifndef AppVersion
  #error Build with tools/build_installer.py
#endif

#define AppName "txtkit"
#define ExeName "txtkit.exe"
#define ProgId "txtkit.File"
; File types offered on the "File types" page, and the ones ticked there by default.
#define DirectTypes ".md,.markdown,.log,.txt,.text,.csv,.sql,.ini,.cfg,.conf,.json,.xml,.yml,.yaml,.toml"
#define DirectDefault ".md,.log,.txt"
; Every type the editor knows: these list it under "Open with".
#define KnownTypes ".txt,.text,.log,.logs,.errlog,.trace,.md,.markdown,.mdown,.rs,.c,.h,.cpp,.cc,.cxx,.hpp,.hh,.hxx,.cs,.java,.js,.mjs,.cjs,.jsx,.ts,.tsx,.py,.pyw,.go,.php,.rb,.sh,.bash,.zsh,.bat,.cmd,.ps1,.psm1,.sql,.ddl,.dml,.tsql,.pgsql,.psql,.pks,.pkb,.pls,.plsql,.mysql,.mariadb,.html,.htm,.xhtml,.xml,.xsd,.xsl,.svg,.csproj,.config,.resx,.css,.json,.jsonc,.jsonl,.ndjson,.yml,.yaml,.toml,.ini,.cfg,.conf,.csv,.tsv,.tab,.psv,.diff,.patch,.mk,.mak,.lua,.pl,.pm,.tex"

[Setup]
AppId={{6DEE3557-8BA9-4220-A75E-8515B3F1559D}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=Pascal Groner
AppPublisherURL=https://github.com/pascalgroner/txtkit-rs
AppSupportURL=https://github.com/pascalgroner/txtkit-rs/issues
AppUpdatesURL=https://github.com/pascalgroner/txtkit-rs/releases
AppCopyright=Copyright (c) Pascal Groner
VersionInfoVersion={#AppVersion}
UninstallDisplayName={#AppName}
; An update replaces the running program: close it (and offer to start it again) instead of failing on a locked file.
CloseApplications=yes
RestartApplications=no
; Windows 10 or newer.
MinVersion=10.0
; No space in the folder name: easier on the command line and in PATH.
DefaultDirName={autopf}\txtkit
DisableDirPage=no
DisableProgramGroupPage=yes
; All users by default (Program Files); "only for me" can be chosen and needs no administrator.
PrivilegesRequired=admin
PrivilegesRequiredOverridesAllowed=dialog commandline
ChangesAssociations=yes
ChangesEnvironment=yes
LicenseFile=..\..\LICENSE
SetupIconFile=..\..\txtkit\assets\icon\txtkit.ico
UninstallDisplayIcon={app}\{#ExeName}
OutputDir={#OutDir}
OutputBaseFilename=txtkit-{#AppVersion}-windows-{#Arch}-setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
#if Arch == "x64"
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#elif Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#endif

[Tasks]
Name: "addtopath"; Description: "Add to PATH (start ""txtkit"" from a terminal)"; Flags: unchecked
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked
Name: "openwith"; Description: "List {#AppName} under ""Open with"" for known text and source files"
Name: "contextmenu"; Description: "Add ""Open with {#AppName}"" to the right-click menu of every file"

[Files]
Source: "{#Binary}"; DestDir: "{app}"; DestName: "{#ExeName}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\THIRD-PARTY-NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\help\txtkit-en.dochelp"; DestDir: "{app}\help"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#ExeName}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#ExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#ExeName}"; Description: "Start {#AppName}"; Flags: nowait postinstall skipifsilent runasoriginaluser
Filename: "ms-settings:defaultapps"; Description: "Open Windows default app settings"; Flags: shellexec nowait postinstall skipifsilent unchecked runasoriginaluser

[Code]
const
  StoreKey = 'Software\{#AppName}';
  Classes = 'Software\Classes\';
  UninstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\{6DEE3557-8BA9-4220-A75E-8515B3F1559D}_is1';

var
  TypesPage: TInputOptionWizardPage;

{ ---- comma separated lists ---- }

function NextItem(var List: String): String;
var P: Integer;
begin
  P := Pos(',', List);
  if P = 0 then begin
    Result := Trim(List);
    List := '';
  end else begin
    Result := Trim(Copy(List, 1, P - 1));
    Delete(List, 1, P);
  end;
end;

function Listed(Item, List: String): Boolean;
begin
  Result := Pos(',' + Lowercase(Item) + ',', ',' + Lowercase(List) + ',') > 0;
end;

{ ---- latest version, checked once when setup starts, 4 seconds at most ---- }

function JsonText(Body, Key: String): String;
var P: Integer;
begin
  Result := '';
  P := Pos('"' + Key + '"', Body);
  if P = 0 then exit;
  Delete(Body, 1, P + Length(Key) + 1);
  P := Pos(':', Body);
  if P = 0 then exit;
  Delete(Body, 1, P);
  P := Pos('"', Body);
  if P = 0 then exit;
  Delete(Body, 1, P);
  P := Pos('"', Body);
  if P > 0 then Result := Copy(Body, 1, P - 1);
end;

{ False when offline, slow, missing or unreadable: setup then simply continues. }
function FetchLatest(var Version, Page: String): Boolean;
var
  Request: Variant;
  Body: String;
begin
  Result := False;
  try
    Request := CreateOleObject('WinHttp.WinHttpRequest.5.1');
    Request.SetTimeouts(4000, 4000, 4000, 4000);
    Request.Open('GET', '{#UpdateUrl}', True);
    Request.Send('');
    if not Request.WaitForResponse(4) then begin
      Log('Version check: no answer within 4 seconds');
      exit;
    end;
    if Request.Status <> 200 then begin
      Log('Version check: HTTP ' + IntToStr(Request.Status));
      exit;
    end;
    Body := Request.ResponseText;
    Version := JsonText(Body, 'version');
    Page := JsonText(Body, 'url');
    Result := Version <> '';
  except
    Log('Version check failed: ' + GetExceptionMessage);
  end;
end;

function InitializeSetup: Boolean;
var
  Version, Page: String;
  Latest, Mine: Int64;
  Code: Integer;
begin
  Result := True;
  if not FetchLatest(Version, Page) then exit;
  if not (StrToVersion(Version, Latest) and StrToVersion('{#AppVersion}', Mine)) then exit;
  if ComparePackedVersion(Latest, Mine) <= 0 then begin
    Log('Version check: this setup is current (' + Version + ' published)');
    exit;
  end;
  Log('Version check: ' + Version + ' is newer than {#AppVersion}');
  if WizardSilent or (Pos('https://', Page) <> 1) then exit;
  if MsgBox('Version ' + Version + ' of {#AppName} is available; this setup installs {#AppVersion}.' + #13#10#13#10 +
    'Open the download page instead?', mbConfirmation, MB_YESNO) = IDYES then begin
    ShellExec('open', Page, '', '', SW_SHOWNORMAL, ewNoWait, Code);
    Result := False;
  end;
end;

{ ---- what is switched on now ---- }

{ The ticked types as they are now; 'none' when there are none. }
function CurrentTypes: String;
var Rest, Ext, Value: String;
begin
  Result := '';
  Rest := '{#DirectTypes}';
  while Rest <> '' do begin
    Ext := NextItem(Rest);
    if RegQueryStringValue(HKA, Classes + Ext, '', Value) and (Value = '{#ProgId}') then begin
      if Result <> '' then Result := Result + ',';
      Result := Result + Ext;
    end;
  end;
  if Result = '' then Result := 'none';
end;

{ An update shows what is set on this machine, also changes made later in Settings > System,
  so that running it keeps them. Versions before this page leave no mark: their choices are remembered by setup. }
function KeepsCurrent: Boolean;
begin
  Result := RegKeyExists(HKA, UninstallKey) and RegValueExists(HKA, StoreKey, 'Managed');
end;


procedure InitializeWizard;
var
  Rest, Item, Ticked: String;
begin
  TypesPage := CreateInputOptionPage(wpSelectTasks, 'File types', 'Which files should {#AppName} open directly?',
    'Ticked types get "Open with {#AppName}" on right-click and open in it on double-click. ' +
    'Where you have already chosen another app in Windows, that choice stays.', False, True);
  Ticked := ExpandConstant('{param:EXT|}');
  if (Ticked = '') and KeepsCurrent then Ticked := CurrentTypes;
  if Ticked = '' then Ticked := GetPreviousData('Direct', '{#DirectDefault}');
  Rest := '{#DirectTypes}';
  while Rest <> '' do begin
    Item := NextItem(Rest);
    TypesPage.Add(Item);
    TypesPage.Values[TypesPage.CheckListBox.Items.Count - 1] := Listed(Item, Ticked);
  end;
end;

function DirectSelection: String;
var I: Integer;
begin
  Result := '';
  for I := 0 to TypesPage.CheckListBox.Items.Count - 1 do
    if TypesPage.Values[I] then begin
      if Result <> '' then Result := Result + ',';
      Result := Result + TypesPage.CheckListBox.Items[I];
    end;
end;

procedure RegisterPreviousData(PreviousDataKey: Integer);
var S: String;
begin
  S := DirectSelection;
  if S = '' then S := 'none';
  SetPreviousData(PreviousDataKey, 'Direct', S);
end;

{ ---- PATH ---- }

function EnvRoot: Integer;
begin
  if IsAdminInstallMode then Result := HKEY_LOCAL_MACHINE else Result := HKEY_CURRENT_USER;
end;

function EnvKey: String;
begin
  if IsAdminInstallMode then Result := 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment'
  else Result := 'Environment';
end;

{ Add or remove the program folder; every other entry stays as it was.
  PATH is left alone when it exists but cannot be read. }
procedure SetOnPath(Add: Boolean);
var
  Old, Rest, Item, Dir, New: String;
  P: Integer;
  Found, Closed, First: Boolean;
begin
  Old := '';
  if RegValueExists(EnvRoot, EnvKey, 'Path') then
    if not RegQueryStringValue(EnvRoot, EnvKey, 'Path', Old) then exit;
  Dir := ExpandConstant('{app}');
  Closed := (Old <> '') and (Old[Length(Old)] = ';');
  Rest := Old;
  if Closed then Delete(Rest, Length(Rest), 1);
  New := '';
  Found := False;
  First := True;
  while Rest <> '' do begin
    P := Pos(';', Rest);
    if P = 0 then begin
      Item := Rest;
      Rest := '';
    end else begin
      Item := Copy(Rest, 1, P - 1);
      Delete(Rest, 1, P);
    end;
    if CompareText(RemoveBackslash(Item), Dir) = 0 then Found := True
    else begin
      if not First then New := New + ';';
      New := New + Item;
      First := False;
    end;
  end;
  if Add then begin
    if Found then exit;
    if New <> '' then New := New + ';';
    New := New + Dir;
  end else if not Found then exit;
  if Closed then New := New + ';';
  RegWriteExpandStringValue(EnvRoot, EnvKey, 'Path', New);
end;

{ ---- tasks of an update ---- }

function OnPath: Boolean;
var Path: String;
begin
  Result := RegQueryStringValue(EnvRoot, EnvKey, 'Path', Path) and
    ((Pos(';' + Lowercase(ExpandConstant('{app}')) + ';', ';' + Lowercase(Path) + ';') > 0) or
     (Pos(';' + Lowercase(ExpandConstant('{app}')) + '\;', ';' + Lowercase(Path) + ';') > 0));
end;

procedure SelectTask(Name: String; On: Boolean);
begin
  if On then WizardSelectTasks(Name) else WizardSelectTasks('!' + Name);
end;

var
  TasksRead: Boolean;

procedure CurPageChanged(CurPageID: Integer);
begin
  { Tasks named on the command line win; going back and forth keeps what was ticked here. }
  if (CurPageID <> wpSelectTasks) or TasksRead or not KeepsCurrent then exit;
  if (ExpandConstant('{param:TASKS|}') <> '') or (ExpandConstant('{param:MERGETASKS|}') <> '') then exit;
  TasksRead := True;
  SelectTask('addtopath', OnPath);
  SelectTask('contextmenu', RegKeyExists(HKA, Classes + '*\shell\txtkit'));
  SelectTask('openwith', RegValueExists(HKA, Classes + '.rs\OpenWithProgids', '{#ProgId}'));
end;

{ ---- file types ---- }

procedure WriteOpenCommand(Key: String);
begin
  RegWriteStringValue(HKA, Key + '\shell\open\command', '', '"' + ExpandConstant('{app}\{#ExeName}') + '" "%1"');
end;

{ Removes everything RegisterTypes wrote and gives the previous default programs back. }
procedure UnregisterTypes;
var
  Rest, Ext, Current, Previous: String;
begin
  Rest := '{#KnownTypes}';
  while Rest <> '' do begin
    Ext := NextItem(Rest);
    RegDeleteValue(HKA, Classes + Ext + '\OpenWithProgids', '{#ProgId}');
    RegDeleteKeyIfEmpty(HKA, Classes + Ext + '\OpenWithProgids');
    RegDeleteKeyIncludingSubkeys(HKA, Classes + 'SystemFileAssociations\' + Ext + '\shell\txtkit');
    if RegQueryStringValue(HKA, Classes + Ext, '', Current) and (Current = '{#ProgId}') then begin
      if RegQueryStringValue(HKA, StoreKey + '\Previous', Ext, Previous) then
        RegWriteStringValue(HKA, Classes + Ext, '', Previous)
      else
        RegDeleteValue(HKA, Classes + Ext, '');
    end;
    RegDeleteKeyIfEmpty(HKA, Classes + Ext);
  end;
  RegDeleteKeyIncludingSubkeys(HKA, Classes + '*\shell\txtkit');
  RegDeleteKeyIncludingSubkeys(HKA, Classes + '{#ProgId}');
  RegDeleteKeyIncludingSubkeys(HKA, Classes + 'Applications\{#ExeName}');
  RegDeleteValue(HKA, 'Software\RegisteredApplications', '{#AppName}');
  RegDeleteKeyIncludingSubkeys(HKA, StoreKey);
end;

{ The "Open with" entry in the right-click menu. }
procedure WriteVerb(Verb: String);
var App: String;
begin
  App := ExpandConstant('{app}\{#ExeName}');
  RegWriteStringValue(HKA, Verb, '', 'Open with {#AppName}');
  RegWriteStringValue(HKA, Verb, 'Icon', App);
  RegWriteStringValue(HKA, Verb + '\command', '', '"' + App + '" "%1"');
end;

procedure RegisterTypes(Direct: String; OpenWith, AllFiles: Boolean);
var
  Rest, Ext, Current, App: String;
begin
  if AllFiles then WriteVerb(Classes + '*\shell\txtkit');
  if (Direct = '') and not OpenWith then exit;
  App := ExpandConstant('{app}\{#ExeName}');
  RegWriteStringValue(HKA, Classes + '{#ProgId}', '', 'Text document ({#AppName})');
  RegWriteStringValue(HKA, Classes + '{#ProgId}\DefaultIcon', '', App + ',0');
  { The name and icon "Open with" lists show. }
  RegWriteStringValue(HKA, Classes + '{#ProgId}\Application', 'ApplicationName', '{#AppName}');
  RegWriteStringValue(HKA, Classes + '{#ProgId}\Application', 'ApplicationIcon', App + ',0');
  WriteOpenCommand(Classes + '{#ProgId}');
  RegWriteStringValue(HKA, Classes + 'Applications\{#ExeName}', 'FriendlyAppName', '{#AppName}');
  WriteOpenCommand(Classes + 'Applications\{#ExeName}');

  Rest := '{#KnownTypes}';
  while Rest <> '' do begin
    Ext := NextItem(Rest);
    if OpenWith or Listed(Ext, Direct) then begin
      RegWriteStringValue(HKA, Classes + Ext + '\OpenWithProgids', '{#ProgId}', '');
      RegWriteStringValue(HKA, Classes + 'Applications\{#ExeName}\SupportedTypes', Ext, '');
    end;
  end;

  Rest := Direct;
  while Rest <> '' do begin
    Ext := NextItem(Rest);
    if not Listed(Ext, '{#DirectTypes}') then continue;
    { The entry for every file covers this one; both would show it twice. }
    if not AllFiles then WriteVerb(Classes + 'SystemFileAssociations\' + Ext + '\shell\txtkit');
    if RegQueryStringValue(HKA, Classes + Ext, '', Current) and (Current <> '') and (Current <> '{#ProgId}') then
      RegWriteStringValue(HKA, StoreKey + '\Previous', Ext, Current);
    RegWriteStringValue(HKA, Classes + Ext, '', '{#ProgId}');
    RegWriteStringValue(HKA, StoreKey + '\Capabilities\FileAssociations', Ext, '{#ProgId}');
  end;
  RegWriteStringValue(HKA, StoreKey + '\Capabilities', 'ApplicationName', '{#AppName}');
  RegWriteStringValue(HKA, StoreKey + '\Capabilities', 'ApplicationDescription', 'Text and Markdown editor');
  RegWriteStringValue(HKA, 'Software\RegisteredApplications', '{#AppName}', StoreKey + '\Capabilities');
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep <> ssPostInstall then exit;
  { An update starts clean, so unticked types and tasks are really removed. }
  UnregisterTypes;
  RegisterTypes(DirectSelection, WizardIsTaskSelected('openwith'), WizardIsTaskSelected('contextmenu'));
  SetOnPath(WizardIsTaskSelected('addtopath'));
  RegWriteStringValue(HKA, StoreKey, 'Managed', '1');
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep <> usUninstall then exit;
  UnregisterTypes;
  SetOnPath(False);
end;
