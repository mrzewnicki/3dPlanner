; Inno Setup 6 Script for Space Designer
; Full Offline Windows Installer (Bundled Python 3.11 + TripoSR + U2Net + DINO/CLIP caches)
; with optional post-install Stable Fast 3D (SF3D) download via ephemeral Hugging Face token
; and strict protection of user projects (data/projects, data/server-projects) and generated
; 3D furniture models (data/assets/uploads/furniture-assets).

#ifndef MyAppVersion
  #define MyAppVersion "0.1.0"
#endif

#define MyAppName "Space Designer"
#define MyAppPublisher "CogiTech"
#define MyAppURL "https://github.com/mrzewnicki/3dPlanner"
#define MyAppExeName "InteriorDesigner.exe"

[Setup]
AppId={{8F9D4A32-6C1E-47B0-9E2A-3D7C5B1A8E40}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} v{#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}/releases
; Install per-user into %LOCALAPPDATA%\InteriorDesigner by default so in-app updates
; and local AI workers never require UAC elevation or administrator privileges.
DefaultDirName={localappdata}\InteriorDesigner
DefaultGroupName={#MyAppName}
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
DisableProgramGroupPage=yes
; Support >2 GB offline AI bundles (~6-7 GB with Python, PyTorch, TripoSR, and DINO/CLIP encoders)
DiskSpanning=yes
SlicesPerDisk=1
DiskSliceSize=2100000000
Compression=lzma2/fast
SolidCompression=no
OutputDir=..\dist
OutputBaseFilename=SpaceDesigner-Setup-v{#MyAppVersion}
SetupIconFile=..\assets\branding\app-icon.ico
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
UninstallDisplayIcon={app}\app\{#MyAppExeName}
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "polish"; MessagesFile: "compiler:Languages\Polish.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Dirs]
; Application and runtime directories
Name: "{app}\app"
Name: "{app}\.cache\image3d-jobs"; Flags: uninsalwaysuninstall
; User data and AI model directories — NEVER deleted on upgrade or default uninstall!
Name: "{app}\data"; Flags: uninsneveruninstall
Name: "{app}\data\projects"; Flags: uninsneveruninstall
Name: "{app}\data\server-projects"; Flags: uninsneveruninstall
Name: "{app}\data\assets"; Flags: uninsneveruninstall
Name: "{app}\data\assets\uploads"; Flags: uninsneveruninstall
Name: "{app}\data\assets\uploads\furniture-assets"; Flags: uninsneveruninstall
Name: "{app}\data\config"; Flags: uninsneveruninstall
Name: "{app}\data\logs"; Flags: uninsneveruninstall
Name: "{app}\models"; Flags: uninsneveruninstall
Name: "{app}\models\stable-fast-3d"; Flags: uninsneveruninstall
Name: "{app}\models\triposr"; Flags: uninsneveruninstall
Name: "{app}\models\image-processing"; Flags: uninsneveruninstall
Name: "{app}\models\hf-cache"; Flags: uninsneveruninstall
Name: "{app}\models\torch-cache"; Flags: uninsneveruninstall

[InstallDelete]
; Clean only stale code binaries/scripts inside {app}\app before upgrading.
; CRITICAL: Never touch {app}\data or {app}\models here!
Type: files; Name: "{app}\app\InteriorDesigner.exe"
Type: files; Name: "{app}\app\server.exe"
Type: files; Name: "{app}\app\web.exe"
Type: filesandordirs; Name: "{app}\app\workers"
Type: filesandordirs; Name: "{app}\app\migrations"
Type: filesandordirs; Name: "{app}\app\scripts"

[Files]
; Code & portable Python runtime zone ({app}\app)
Source: "..\dist\staging\app\*"; DestDir: "{app}\app"; Flags: ignoreversion recursesubdirs createallsubdirs
; Offline AI models zone ({app}\models) — preserve existing user-downloaded weights
Source: "..\dist\staging\models\*"; DestDir: "{app}\models"; Flags: ignoreversion recursesubdirs createallsubdirs onlyifdoesntexist uninsneveruninstall

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\app\{#MyAppExeName}"; WorkingDir: "{app}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\app\{#MyAppExeName}"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\app\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; WorkingDir: "{app}"; Flags: nowait postinstall skipifsilent

[Code]
function SetEnvironmentVariableW(lpName: string; lpValue: string): BOOL;
  external 'SetEnvironmentVariableW@kernel32.dll stdcall';

var
  Sf3dPage: TWizardPage;
  Sf3dInfoLabel: TNewStaticText;
  Sf3dLicenseLinkLabel: TNewStaticText;
  Sf3dEnableCheckbox: TNewCheckBox;
  Sf3dTokenLabel: TNewStaticText;
  Sf3dTokenEdit: TPasswordEdit;

procedure OnSf3dCheckboxClick(Sender: TObject);
begin
  Sf3dTokenEdit.Enabled := Sf3dEnableCheckbox.Checked;
  Sf3dTokenLabel.Enabled := Sf3dEnableCheckbox.Checked;
end;

procedure OnSf3dLicenseLinkClick(Sender: TObject);
var
  ErrorCode: Integer;
begin
  ShellExec('open', 'https://huggingface.co/stabilityai/stable-fast-3d', '', '', SW_SHOWNORMAL, ewNoWait, ErrorCode);
end;

procedure CreateSf3dWizardPage();
begin
  Sf3dPage := CreateCustomPage(
    wpSelectTasks,
    'Model AI Image-to-3D — Stable Fast 3D (Opcjonalnie)',
    'Skonfiguruj główny model rekonstrukcji 3D PBR lub kontynuuj z wbudowanym modelem TripoSR offline.'
  );

  Sf3dInfoLabel := TNewStaticText.Create(Sf3dPage);
  Sf3dInfoLabel.Parent := Sf3dPage.Surface;
  Sf3dInfoLabel.Left := 0;
  Sf3dInfoLabel.Top := 0;
  Sf3dInfoLabel.Width := Sf3dPage.SurfaceWidth;
  Sf3dInfoLabel.AutoSize := True;
  Sf3dInfoLabel.WordWrap := True;
  Sf3dInfoLabel.Caption :=
    'Instalator zawiera w pełni offline model TripoSR (licencja MIT) oraz segmentację tła U2Net, ' +
    'dzięki czemu generowanie mebli 3D ze zdjęć działa od razu po instalacji bez dostępu do internetu.' + #13#10 + #13#10 +
    'Opcjonalnie możesz teraz pobrać główny model Stable Fast 3D (stabilityai/stable-fast-3d), który ' +
    'generuje wyższej jakości siatki z teksturami PBR. Wymaga to bezpłatnego zaakceptowania licencji ' +
    'Stability AI Community License na koncie Hugging Face oraz podania tokenu odczytu (hf_...).';

  Sf3dLicenseLinkLabel := TNewStaticText.Create(Sf3dPage);
  Sf3dLicenseLinkLabel.Parent := Sf3dPage.Surface;
  Sf3dLicenseLinkLabel.Left := 0;
  Sf3dLicenseLinkLabel.Top := Sf3dInfoLabel.Top + Sf3dInfoLabel.Height + ScaleY(10);
  Sf3dLicenseLinkLabel.Caption := 'Otwórz stronę licencji: https://huggingface.co/stabilityai/stable-fast-3d';
  Sf3dLicenseLinkLabel.Font.Style := [fsUnderline];
  Sf3dLicenseLinkLabel.Font.Color := clBlue;
  Sf3dLicenseLinkLabel.Cursor := crHand;
  Sf3dLicenseLinkLabel.OnClick := @OnSf3dLicenseLinkClick;

  Sf3dEnableCheckbox := TNewCheckBox.Create(Sf3dPage);
  Sf3dEnableCheckbox.Parent := Sf3dPage.Surface;
  Sf3dEnableCheckbox.Left := 0;
  Sf3dEnableCheckbox.Top := Sf3dLicenseLinkLabel.Top + Sf3dLicenseLinkLabel.Height + ScaleY(16);
  Sf3dEnableCheckbox.Width := Sf3dPage.SurfaceWidth;
  Sf3dEnableCheckbox.Caption := 'Pobierz i zainstaluj model Stable Fast 3D (wymaga tokenu Hugging Face i internetu)';
  Sf3dEnableCheckbox.Checked := False;
  Sf3dEnableCheckbox.OnClick := @OnSf3dCheckboxClick;

  Sf3dTokenLabel := TNewStaticText.Create(Sf3dPage);
  Sf3dTokenLabel.Parent := Sf3dPage.Surface;
  Sf3dTokenLabel.Left := 0;
  Sf3dTokenLabel.Top := Sf3dEnableCheckbox.Top + Sf3dEnableCheckbox.Height + ScaleY(12);
  Sf3dTokenLabel.Width := Sf3dPage.SurfaceWidth;
  Sf3dTokenLabel.Caption := 'Token dostępowy Hugging Face Read (hf_...) — przekazywany wyłącznie w pamięci RAM:';
  Sf3dTokenLabel.Enabled := False;

  Sf3dTokenEdit := TPasswordEdit.Create(Sf3dPage);
  Sf3dTokenEdit.Parent := Sf3dPage.Surface;
  Sf3dTokenEdit.Left := 0;
  Sf3dTokenEdit.Top := Sf3dTokenLabel.Top + Sf3dTokenLabel.Height + ScaleY(6);
  Sf3dTokenEdit.Width := Sf3dPage.SurfaceWidth;
  Sf3dTokenEdit.Text := '';
  Sf3dTokenEdit.Enabled := False;
end;

procedure InitializeWizard();
begin
  CreateSf3dWizardPage();
end;

function NextButtonClick(CurPageID: Integer): Boolean;
var
  TokenTrimmed: string;
begin
  Result := True;
  if (Sf3dPage <> nil) and (CurPageID = Sf3dPage.ID) and Sf3dEnableCheckbox.Checked then
  begin
    TokenTrimmed := Trim(Sf3dTokenEdit.Text);
    if (Length(TokenTrimmed) < 6) or (Copy(TokenTrimmed, 1, 3) <> 'hf_') then
    begin
      MsgBox(
        'Podaj prawidłowy token Hugging Face rozpoczynający się od "hf_..." lub odznacz opcję ' +
        'pobierania Stable Fast 3D (aplikacja będzie od razu działać z wbudowanym modelem TripoSR).',
        mbError,
        MB_OK
      );
      Result := False;
    end;
  end;
end;

function PromptForHfToken(var AToken: string): Boolean;
var
  Form: TSetupForm;
  PromptLabel: TNewStaticText;
  TokenInput: TPasswordEdit;
  OkButton, CancelButton: TNewButton;
begin
  Result := False;
  Form := CreateCustomForm(ScaleX(420), ScaleY(150), False, True);
  try
    Form.Caption := 'Token Hugging Face dla Stable Fast 3D';

    PromptLabel := TNewStaticText.Create(Form);
    PromptLabel.Parent := Form;
    PromptLabel.Left := ScaleX(12);
    PromptLabel.Top := ScaleY(12);
    PromptLabel.Width := Form.ClientWidth - ScaleX(24);
    PromptLabel.Caption := 'Wklej token Hugging Face (hf_...):';

    TokenInput := TPasswordEdit.Create(Form);
    TokenInput.Parent := Form;
    TokenInput.Left := ScaleX(12);
    TokenInput.Top := PromptLabel.Top + PromptLabel.Height + ScaleY(8);
    TokenInput.Width := Form.ClientWidth - ScaleX(24);
    TokenInput.Text := AToken;

    OkButton := TNewButton.Create(Form);
    OkButton.Parent := Form;
    OkButton.Width := ScaleX(80);
    OkButton.Height := ScaleY(24);
    OkButton.Left := Form.ClientWidth - ScaleX(176);
    OkButton.Top := Form.ClientHeight - ScaleY(36);
    OkButton.Caption := SetupMessage(msgButtonOK);
    OkButton.ModalResult := mrOk;
    OkButton.Default := True;

    CancelButton := TNewButton.Create(Form);
    CancelButton.Parent := Form;
    CancelButton.Width := ScaleX(80);
    CancelButton.Height := ScaleY(24);
    CancelButton.Left := Form.ClientWidth - ScaleX(88);
    CancelButton.Top := Form.ClientHeight - ScaleY(36);
    CancelButton.Caption := SetupMessage(msgButtonCancel);
    CancelButton.ModalResult := mrCancel;
    CancelButton.Cancel := True;

    Form.ActiveControl := TokenInput;
    if Form.ShowModal() = mrOk then
    begin
      AToken := TokenInput.Text;
      Result := True;
    end;
    TokenInput.Text := '';
  finally
    Form.Free();
  end;
end;

procedure RunSf3dInstallHelper();
var
  PythonExe: string;
  HelperScript: string;
  ModelsRoot: string;
  CmdParams: string;
  CurrentToken: string;
  ResultCode: Integer;
  KeepTrying: Boolean;
  PromptToken: string;
begin
  if (Sf3dPage = nil) or (not Sf3dEnableCheckbox.Checked) then
    Exit;

  CurrentToken := Trim(Sf3dTokenEdit.Text);
  if CurrentToken = '' then
    Exit;

  PythonExe := ExpandConstant('{app}\app\runtime\python\python.exe');
  HelperScript := ExpandConstant('{app}\app\scripts\install-sf3d.py');
  ModelsRoot := ExpandConstant('{app}\models');

  if (not FileExists(PythonExe)) or (not FileExists(HelperScript)) then
  begin
    MsgBox(
      'Nie znaleziono środowiska Python (' + PythonExe + ') ani skryptu pomocniczego SF3D. ' +
      'Model Stable Fast 3D będzie można doinstalować później z poziomu aplikacji.',
      mbInformation,
      MB_OK
    );
    Exit;
  end;

  CmdParams := '"' + HelperScript + '" --models-root "' + ModelsRoot + '"';
  KeepTrying := True;

  while KeepTrying do
  begin
    WizardForm.StatusLabel.Caption := 'Pobieranie modelu AI Stable Fast 3D z Hugging Face (ok. 1.5 GB)...';
    // Pass token exclusively via process environment variable in RAM so it never appears
    // on the process command line or in Inno Setup installation logs.
    SetEnvironmentVariableW('_EPHEMERAL_HF_TOK', CurrentToken);
    try
      if not Exec(PythonExe, CmdParams, ExpandConstant('{app}'), SW_HIDE, ewWaitUntilTerminated, ResultCode) then
        ResultCode := -1;
    finally
      SetEnvironmentVariableW('_EPHEMERAL_HF_TOK', '');
    end;

    if ResultCode = 0 then
    begin
      KeepTrying := False;
    end
    else
    begin
      if ResultCode = 2 then
      begin
        if MsgBox(
          'Autoryzacja Hugging Face dla modelu stabilityai/stable-fast-3d nie powiodła się (kod 401/403).' + #13#10 + #13#10 +
          'Upewnij się, że:' + #13#10 +
          '1. Zaakceptowałeś licencję na https://huggingface.co/stabilityai/stable-fast-3d' + #13#10 +
          '2. Podany token "hf_..." posiada uprawnienia odczytu (Read) dla repozytoriów gated.' + #13#10 + #13#10 +
          'Czy chcesz wpisać inny token i spróbować ponownie?' + #13#10 +
          '(Wybór "Nie" dokończy instalację z gotowym modelem TripoSR offline).',
          mbConfirmation,
          MB_YESNO
        ) = IDYES then
        begin
          PromptToken := CurrentToken;
          if PromptForHfToken(PromptToken) then
          begin
            CurrentToken := Trim(PromptToken);
            if CurrentToken = '' then
              KeepTrying := False;
          end
          else
            KeepTrying := False;
        end
        else
          KeepTrying := False;
      end
      else
      begin
        if MsgBox(
          'Nie udało się pobrać modelu Stable Fast 3D (błąd sieci lub zapisu, kod: ' + IntToStr(ResultCode) + ').' + #13#10 + #13#10 +
          'Wbudowany model TripoSR (MIT) jest już zainstalowany i działa offline.' + #13#10 +
          'Czy chcesz ponowić próbę pobrania Stable Fast 3D teraz?',
          mbConfirmation,
          MB_YESNO
        ) = IDNO then
        begin
          KeepTrying := False;
        end;
      end;
    end;
  end;

  // Wipe token from wizard UI control memory
  Sf3dTokenEdit.Text := '';
  CurrentToken := '';
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssPostInstall then
  begin
    RunSf3dInstallHelper();
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  DataDir: string;
  ModelsDir: string;
  CacheDir: string;
  KeepUserData: Boolean;
begin
  if CurUninstallStep = usUninstall then
  begin
    // Always remove temporary job/update caches on uninstall
    CacheDir := ExpandConstant('{app}\.cache');
    if DirExists(CacheDir) then
      DelTree(CacheDir, True, True, True);

    DataDir := ExpandConstant('{app}\data');
    ModelsDir := ExpandConstant('{app}\models');

    if DirExists(DataDir) or DirExists(ModelsDir) then
    begin
      if UninstallSilent then
      begin
        // In silent uninstalls, ALWAYS preserve user projects and generated 3D models.
        KeepUserData := True;
      end
      else
      begin
        // Default button = YES (keep user projects and generated 3D furniture models).
        KeepUserData := (
          MsgBox(
            'Czy chcesz ZACHOWAĆ swoje zapisane projekty wnętrz (' + DataDir + '\projects) ' +
            'oraz wygenerowane modele mebli 3D (' + DataDir + '\assets\uploads\furniture-assets) ' +
            'i pobrane wagi modeli AI?' + #13#10 + #13#10 +
            '• Wybierz TAK (zalecane), aby zachować wszystkie projekty i modele 3D na dysku.' + #13#10 +
            '• Wybierz NIE, jeśli chcesz bezpowrotnie usunąć wszystkie dane użytkownika i modele.',
            mbConfirmation,
            MB_YESNO or MB_DEFBUTTON1
          ) = IDYES
        );
      end;

      if not KeepUserData then
      begin
        if DirExists(DataDir) then
          DelTree(DataDir, True, True, True);
        if DirExists(ModelsDir) then
          DelTree(ModelsDir, True, True, True);
      end;
    end;
  end;
end;
