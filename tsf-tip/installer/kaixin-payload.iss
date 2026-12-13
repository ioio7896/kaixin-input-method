; Keep these two entries first for ExtractTemporaryFile during upgrade checks.
Source: "{#KXPackageDir}\srf_ime_setup.exe"; DestDir: "{app}"; Flags: ignoreversion uninsrestartdelete; Check: ShouldCopyFile('srf_ime_setup.exe')
Source: "{#KXPackageDir}\package_manifest.sha256"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#KXPackageDir}\current_runtime_payload.txt"; DestDir: "{app}"; DestName: "staged_runtime_payload.txt"; Flags: ignoreversion

; Give every Check a stable relative path even during setup's early evaluation.
#define KXManifest FileOpen(KXPackageDir + "\package_manifest.sha256")
#sub KXEmitFile
  #define KXLine FileRead(KXManifest)
  #if KXLine != ""
    #if Copy(KXLine, 65, 2) != " *"
      #error Invalid package manifest record
    #endif
    #define KXRel StringChange(Copy(KXLine, 67), "/", "\")
    #if KXRel == "" || Pos("'", KXRel) || Pos("""", KXRel) || Pos("{", KXRel) || Pos(":", KXRel) || Pos("..\", KXRel) || Pos("\", KXRel) == 1
      #error Invalid package path
    #endif
    #define KXName LowerCase(KXRel)
    #define KXDest "{app}" + (Pos("\", KXRel) ? "\" + ExtractFileDir(KXRel) : "")
    #if Pos("rapidocrlite\", KXName) == 1
      #if KXIncludeOcr == "1"
Source: "{#KXPackageDir}\{#KXRel}"; DestDir: "{#KXDest}"; Flags: ignoreversion uninsrestartdelete; Check: ShouldInstallRapidOcrPayload('{#KXRel}')
      #endif
    #elif KXName != "srf_ime_setup.exe" && KXName != "current_runtime_payload.txt" && KXName != "component_manifest.ini" && Pos("models\", KXName) != 1
Source: "{#KXPackageDir}\{#KXRel}"; DestDir: "{#KXDest}"; Flags: ignoreversion uninsrestartdelete; Check: ShouldCopyFile('{#KXRel}')
    #endif
  #endif
#endsub
#for {0; !FileEof(KXManifest); 0} KXEmitFile
#expr FileClose(KXManifest)
Source: "{#KXPackageDir}\component_manifest.ini"; DestDir: "{app}"; Flags: ignoreversion uninsrestartdelete solidbreak; Check: ShouldCopyFile('component_manifest.ini')
