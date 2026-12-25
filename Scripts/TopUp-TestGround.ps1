param(
    [ValidateSet('D', 'F')]
    [string]$Drive,
    [string]$Root,
    [switch]$Reset
)

$ErrorActionPreference = 'Stop'

if (-not $Root) {
    if (-not $Drive) {
        while ($true) {
            $choice = Read-Host 'Pick test-ground drive: [D] SSD (D:\Dev\hodoku\test-ground) or [F] HDD (F:\Dev\hodoku\test-ground) [D]'
            if ([string]::IsNullOrWhiteSpace($choice) -or $choice.Trim() -match '^[Dd]$') {
                $Drive = 'D'
                break
            }
            if ($choice.Trim() -match '^[Ff]$') {
                $Drive = 'F'
                break
            }
            Write-Host 'Please enter D or F.' -ForegroundColor Yellow
        }
    }
    $Root = "$Drive`:\Dev\hodoku\test-ground"
}

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot '..')
$SevenZip = Join-Path $RepoRoot 'hodoku\resources\7z\7z.exe'
$Fixtures = Join-Path $RepoRoot 'hodoku\core\tests\fixtures\archives'

if (-not (Test-Path -LiteralPath $SevenZip)) {
    throw "Bundled 7z.exe not found at: $SevenZip"
}
if (-not (Test-Path -LiteralPath $Fixtures)) {
    throw "RAR fixture directory not found at: $Fixtures"
}

if ($Reset -and (Test-Path -LiteralPath $Root)) {
    Write-Host "Resetting $Root ..."
    Remove-Item -LiteralPath $Root -Recurse -Force
}

$Created = 0
$Skipped = 0

function Ensure-Dir([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path)) {
        New-Item -ItemType Directory -Path $Path -Force | Out-Null
    }
}

function Invoke-7z([string[]]$Arguments, [string]$WorkDir) {
    Push-Location -LiteralPath $WorkDir
    try {
        $output = & $SevenZip @Arguments 2>&1
        if ($LASTEXITCODE -ne 0) {
            throw "7z failed (exit $LASTEXITCODE): $($output -join "`n")"
        }
    } finally {
        Pop-Location
    }
}

function New-TempStaging {
    $dir = Join-Path ([IO.Path]::GetTempPath()) ("hodoku-tg-" + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $dir -Force | Out-Null
    return $dir
}

function Build-IfMissing([string]$TargetPath, [scriptblock]$Builder) {
    if (Test-Path -LiteralPath $TargetPath) {
        $script:Skipped++
        return
    }
    Ensure-Dir (Split-Path -Parent $TargetPath)
    $staging = New-TempStaging
    try {
        & $Builder $staging
        $script:Created++
        Write-Host "  [created] $(Split-Path -Leaf (Split-Path -Parent $TargetPath))\$(Split-Path -Leaf $TargetPath)"
    } finally {
        if (Test-Path -LiteralPath $staging) {
            Remove-Item -LiteralPath $staging -Recurse -Force
        }
    }
}

function Copy-FixtureIfMissing([string]$FixtureName, [string]$DestDir) {
    $dest = Join-Path $DestDir $FixtureName
    if (Test-Path -LiteralPath $dest) {
        $script:Skipped++
        return
    }
    Ensure-Dir $DestDir
    Copy-Item -LiteralPath (Join-Path $Fixtures $FixtureName) -Destination $dest
    $script:Created++
    Write-Host "  [copied]  $(Split-Path -Leaf $DestDir)\$FixtureName"
}

function Get-Crc32([byte[]]$Data) {
    [uint32]$crc = 0xFFFFFFFFL
    foreach ($b in $Data) {
        $crc = $crc -bxor [uint32]$b
        for ($i = 0; $i -lt 8; $i++) {
            if (($crc -band 1) -ne 0) {
                $crc = ($crc -shr 1) -bxor 0xEDB88320L
            } else {
                $crc = $crc -shr 1
            }
        }
    }
    return ([uint32]($crc -bxor 0xFFFFFFFFL))
}

function Write-StoredRawNameZip([string]$OutPath, [byte[]]$RawName, [byte[]]$Data) {
    [uint32]$crc = Get-Crc32 $Data
    [uint32]$len = [uint32]$Data.Length
    [uint16]$nameLen = [uint16]$RawName.Length

    $ms = New-Object IO.MemoryStream
    $bw = New-Object IO.BinaryWriter($ms)
    try {
        # Local file header (UTF-8 flag bit 11 intentionally OFF to simulate legacy Shift-JIS ZIP).
        $bw.Write([uint32]0x04034B50)
        $bw.Write([uint16]20)
        $bw.Write([uint16]0)
        $bw.Write([uint16]0)
        $bw.Write([uint16]0)
        $bw.Write([uint16]0)
        $bw.Write($crc)
        $bw.Write($len)
        $bw.Write($len)
        $bw.Write($nameLen)
        $bw.Write([uint16]0)
        $bw.Write($RawName)
        $bw.Write($Data)

        [uint32]$cdOffset = [uint32]$ms.Position

        # Central directory header.
        $bw.Write([uint32]0x02014B50)
        $bw.Write([uint16]20)
        $bw.Write([uint16]20)
        $bw.Write([uint16]0)
        $bw.Write([uint16]0)
        $bw.Write([uint16]0)
        $bw.Write([uint16]0)
        $bw.Write($crc)
        $bw.Write($len)
        $bw.Write($len)
        $bw.Write($nameLen)
        $bw.Write([uint16]0)
        $bw.Write([uint16]0)
        $bw.Write([uint16]0)
        $bw.Write([uint16]0)
        $bw.Write([uint32]0)
        $bw.Write([uint32]0)
        $bw.Write($RawName)

        [uint32]$cdSize = [uint32]$ms.Position - $cdOffset

        # End of central directory record.
        $bw.Write([uint32]0x06054B50)
        $bw.Write([uint16]0)
        $bw.Write([uint16]0)
        $bw.Write([uint16]1)
        $bw.Write([uint16]1)
        $bw.Write($cdSize)
        $bw.Write($cdOffset)
        $bw.Write([uint16]0)

        [IO.File]::WriteAllBytes($OutPath, $ms.ToArray())
    } finally {
        $bw.Dispose()
        $ms.Dispose()
    }
}

function Write-PseudoRandomFile([string]$Path, [int]$SizeBytes, [int]$Seed) {
    $rng = New-Object System.Random($Seed)
    $chunk = New-Object byte[] (65536)
    $fs = [IO.File]::Create($Path)
    try {
        $remaining = $SizeBytes
        while ($remaining -gt 0) {
            $rng.NextBytes($chunk)
            $count = [Math]::Min($remaining, $chunk.Length)
            $fs.Write($chunk, 0, $count)
            $remaining -= $count
        }
    } finally {
        $fs.Dispose()
    }
}

Write-Host "Preparing Hodoku test ground in $Root ..."
Ensure-Dir $Root

$dirBasic = Join-Path $Root '01-Basic'
$dirPasswords = Join-Path $Root '02-Passwords'
$dirSplit = Join-Path $Root '03-Split'
$dirConflicts = Join-Path $Root '04-Conflicts'
$dirEdge = Join-Path $Root '05-EdgeCases'
$dirSpeed = Join-Path $Root '06-Speed-and-Delay'

foreach ($d in @($dirBasic, $dirPasswords, $dirSplit, $dirConflicts, $dirEdge, $dirSpeed)) {
    Ensure-Dir $d
}

# 01-Basic
Build-IfMissing (Join-Path $dirBasic 'SingleFile.zip') {
    param($s)
    Set-Content -LiteralPath (Join-Path $s 'hello.txt') -Value 'Single file Smart extraction test.' -Encoding utf8
    Invoke-7z @('a', '-tzip', '-y', (Join-Path $dirBasic 'SingleFile.zip'), '*') $s
}

Build-IfMissing (Join-Path $dirBasic 'SingleFolder.zip') {
    param($s)
    $sub = Join-Path $s 'AlbumFolder'
    Ensure-Dir $sub
    Set-Content -LiteralPath (Join-Path $sub 'track01.txt') -Value 'Inside single top-level folder.' -Encoding utf8
    Set-Content -LiteralPath (Join-Path $sub 'cover.txt') -Value 'Cover placeholder.' -Encoding utf8
    Invoke-7z @('a', '-tzip', '-y', (Join-Path $dirBasic 'SingleFolder.zip'), '*') $s
}

Build-IfMissing (Join-Path $dirBasic 'MultiItems.zip') {
    param($s)
    1..4 | ForEach-Object {
        Set-Content -LiteralPath (Join-Path $s "file_$_.txt") -Value "Loose file #$_ for Smart/Folder/Here tests." -Encoding utf8
    }
    Invoke-7z @('a', '-tzip', '-y', (Join-Path $dirBasic 'MultiItems.zip'), '*') $s
}

Build-IfMissing (Join-Path $dirBasic 'Sample.7z') {
    param($s)
    $sub = Join-Path $s 'notes'
    Ensure-Dir $sub
    Set-Content -LiteralPath (Join-Path $s 'readme.txt') -Value 'Sample 7-Zip multi-item archive.' -Encoding utf8
    Set-Content -LiteralPath (Join-Path $sub 'detail.txt') -Value 'Nested folder inside 7z.' -Encoding utf8
    Invoke-7z @('a', '-t7z', '-y', (Join-Path $dirBasic 'Sample.7z'), '*') $s
}

Build-IfMissing (Join-Path $dirBasic 'Bundle.tar.gz') {
    param($s)
    Set-Content -LiteralPath (Join-Path $s 'one.txt') -Value 'Tar gzip item one.' -Encoding utf8
    Set-Content -LiteralPath (Join-Path $s 'two.txt') -Value 'Tar gzip item two.' -Encoding utf8
    $tar = Join-Path $s 'Bundle.tar'
    Invoke-7z @('a', '-ttar', '-y', $tar, 'one.txt', 'two.txt') $s
    Invoke-7z @('a', '-tgzip', '-y', (Join-Path $dirBasic 'Bundle.tar.gz'), $tar) $s
}

# 02-Passwords
Build-IfMissing (Join-Path $dirPasswords 'SavedPw-Zip.zip') {
    param($s)
    Set-Content -LiteralPath (Join-Path $s 'secret.txt') -Value 'AES-256 ZIP unlocked by saved password.' -Encoding utf8
    Invoke-7z @('a', '-tzip', '-mem=AES256', '-phodoku-test', '-y', (Join-Path $dirPasswords 'SavedPw-Zip.zip'), '*') $s
}

Build-IfMissing (Join-Path $dirPasswords 'SavedPw-7z.7z') {
    param($s)
    Set-Content -LiteralPath (Join-Path $s 'secret.txt') -Value '7-Zip unlocked by saved password.' -Encoding utf8
    Invoke-7z @('a', '-t7z', '-phodoku-test', '-y', (Join-Path $dirPasswords 'SavedPw-7z.7z'), '*') $s
}

Build-IfMissing (Join-Path $dirPasswords 'PromptPw-Zip.zip') {
    param($s)
    Set-Content -LiteralPath (Join-Path $s 'prompt.txt') -Value 'AES-256 ZIP meant to trigger password prompt.' -Encoding utf8
    Invoke-7z @('a', '-tzip', '-mem=AES256', '-pask-me-123', '-y', (Join-Path $dirPasswords 'PromptPw-Zip.zip'), '*') $s
}

Build-IfMissing (Join-Path $dirPasswords 'HiddenNames-7z.7z') {
    param($s)
    Set-Content -LiteralPath (Join-Path $s 'hidden-entry.txt') -Value '7-Zip with encrypted file headers (-mhe=on).' -Encoding utf8
    Invoke-7z @('a', '-t7z', '-mhe=on', '-pask-me-123', '-y', (Join-Path $dirPasswords 'HiddenNames-7z.7z'), '*') $s
}

Copy-FixtureIfMissing 'rar5-psw.rar' $dirPasswords
Copy-FixtureIfMissing 'rar5-hpsw.rar' $dirPasswords
Copy-FixtureIfMissing 'rar3-comment-hpsw.rar' $dirPasswords

# 03-Split
$splitFirst = Join-Path $dirSplit 'Split7z.7z.001'
if (-not (Test-Path -LiteralPath $splitFirst)) {
    $staging = New-TempStaging
    try {
        Write-PseudoRandomFile (Join-Path $staging 'payload.bin') (260 * 1024) 42
        Invoke-7z @('a', '-t7z', '-v100k', '-y', (Join-Path $dirSplit 'Split7z.7z'), 'payload.bin') $staging
        $Created++
        Write-Host '  [created] 03-Split\Split7z.7z.001..003'
    } finally {
        if (Test-Path -LiteralPath $staging) {
            Remove-Item -LiteralPath $staging -Recurse -Force
        }
    }
} else {
    $Skipped++
}

Copy-FixtureIfMissing 'rar5-vols.part1.rar' $dirSplit
Copy-FixtureIfMissing 'rar5-vols.part2.rar' $dirSplit
Copy-FixtureIfMissing 'rar5-vols.part3.rar' $dirSplit
Copy-FixtureIfMissing 'rar3-old.rar' $dirSplit
Copy-FixtureIfMissing 'rar3-old.r00' $dirSplit
Copy-FixtureIfMissing 'rar3-old.r01' $dirSplit
Copy-FixtureIfMissing 'missing.part1.rar' $dirSplit

# 04-Conflicts
Build-IfMissing (Join-Path $dirConflicts 'ConflictFirst.zip') {
    param($s)
    Set-Content -LiteralPath (Join-Path $s 'Collision.txt') -Value 'FIRST version of Collision.txt' -Encoding utf8
    $sub = Join-Path $s 'ConflictFolder'
    Ensure-Dir $sub
    Set-Content -LiteralPath (Join-Path $sub 'inside.txt') -Value 'FIRST version inside ConflictFolder' -Encoding utf8
    Set-Content -LiteralPath (Join-Path $sub 'only_first.txt') -Value 'Exists only in ConflictFirst.zip' -Encoding utf8
    Invoke-7z @('a', '-tzip', '-y', (Join-Path $dirConflicts 'ConflictFirst.zip'), '*') $s
}

Build-IfMissing (Join-Path $dirConflicts 'ConflictSecond.zip') {
    param($s)
    Set-Content -LiteralPath (Join-Path $s 'Collision.txt') -Value 'SECOND version of Collision.txt' -Encoding utf8
    $sub = Join-Path $s 'ConflictFolder'
    Ensure-Dir $sub
    Set-Content -LiteralPath (Join-Path $sub 'inside.txt') -Value 'SECOND version inside ConflictFolder' -Encoding utf8
    Set-Content -LiteralPath (Join-Path $sub 'only_second.txt') -Value 'Exists only in ConflictSecond.zip' -Encoding utf8
    Invoke-7z @('a', '-tzip', '-y', (Join-Path $dirConflicts 'ConflictSecond.zip'), '*') $s
}

# 05-EdgeCases
Build-IfMissing (Join-Path $dirEdge 'ShiftJIS-Names.zip') {
    param($s)
    # Raw CP932 bytes for "音声/表現テスト.txt" (includes 0x95 0x5C trail byte for 表).
    [byte[]]$rawName = @(
        0x89, 0xB9, 0x90, 0xBA, 0x2F,
        0x95, 0x5C, 0x8C, 0xBB, 0x83, 0x65, 0x83, 0x58, 0x83, 0x67,
        0x2E, 0x74, 0x78, 0x74
    )
    [byte[]]$data = [Text.Encoding]::UTF8.GetBytes('Shift-JIS filename decoding test (includes 0x5C trail byte).')
    Write-StoredRawNameZip (Join-Path $dirEdge 'ShiftJIS-Names.zip') $rawName $data
}

Build-IfMissing (Join-Path $dirEdge 'ClutterAndNested.zip') {
    param($s)
    $mac = Join-Path $s '__MACOSX'
    Ensure-Dir $mac
    Set-Content -LiteralPath (Join-Path $mac '._KeepMe.txt') -Value 'macOS resource fork' -Encoding utf8
    Set-Content -LiteralPath (Join-Path $s 'Thumbs.db') -Value 'thumbs clutter' -Encoding utf8
    Set-Content -LiteralPath (Join-Path $s '.DS_Store') -Value 'ds_store clutter' -Encoding utf8
    Set-Content -LiteralPath (Join-Path $s 'desktop.ini') -Value '[.ShellClassInfo]' -Encoding utf8
    Set-Content -LiteralPath (Join-Path $s 'KeepMe.txt') -Value 'Real file that must be extracted.' -Encoding utf8
    $innerSrc = Join-Path $s '_inner'
    Ensure-Dir $innerSrc
    Set-Content -LiteralPath (Join-Path $innerSrc 'still_packed.txt') -Value 'Nested archive must stay packed.' -Encoding utf8
    Invoke-7z @('a', '-tzip', '-y', (Join-Path $s 'Nested.zip'), '*') $innerSrc
    Remove-Item -LiteralPath $innerSrc -Recurse -Force
    Invoke-7z @('a', '-tzip', '-y', (Join-Path $dirEdge 'ClutterAndNested.zip'), '*') $s
}

Build-IfMissing (Join-Path $dirEdge 'Damaged.zip') {
    param($s)
    [IO.File]::WriteAllBytes((Join-Path $dirEdge 'Damaged.zip'), [Text.Encoding]::ASCII.GetBytes('This is not a valid ZIP archive.'))
}

# 06-Speed-and-Delay
Build-IfMissing (Join-Path $dirSpeed 'Quick-10KB.zip') {
    param($s)
    Write-PseudoRandomFile (Join-Path $s 'quick.bin') 10240 101
    Invoke-7z @('a', '-tzip', '-mx=1', '-y', (Join-Path $dirSpeed 'Quick-10KB.zip'), '*') $s
}

Build-IfMissing (Join-Path $dirSpeed 'Slow-Large-160MB.zip') {
    param($s)
    1..4 | ForEach-Object {
        Write-PseudoRandomFile (Join-Path $s "track_0$_.bin") (40 * 1024 * 1024) (1000 + $_)
    }
    Invoke-7z @('a', '-tzip', '-mx=1', '-y', (Join-Path $dirSpeed 'Slow-Large-160MB.zip'), '*') $s
}

Build-IfMissing (Join-Path $dirSpeed 'ManySmall-2500.zip') {
    param($s)
    [byte[]]$payload = [Text.Encoding]::ASCII.GetBytes(('H' * 2048))
    for ($i = 0; $i -lt 2500; $i++) {
        $bucket = 'dir_{0:D2}' -f ($i % 25)
        $bucketPath = Join-Path $s $bucket
        if (-not (Test-Path -LiteralPath $bucketPath)) {
            New-Item -ItemType Directory -Path $bucketPath -Force | Out-Null
        }
        $file = Join-Path $bucketPath ('item_{0:D4}.txt' -f $i)
        [IO.File]::WriteAllBytes($file, $payload)
    }
    Invoke-7z @('a', '-tzip', '-mx=1', '-y', (Join-Path $dirSpeed 'ManySmall-2500.zip'), '*') $s
}

# Always refresh README.txt
$readme = @'
Hodoku Test Ground
==================
Re-run `Scripts\Hodoku - TopUp-TestGround.cmd` to replace deleted archives without
touching extracted outputs. Pass `-Drive D` (SSD) or `-Drive F` (HDD) to skip the
prompt, `-Root <path>` for a custom folder, or `-Reset` to wipe and rebuild clean.

This script never touches `%LocalAppData%\Hodoku\archive-passwords.txt` or settings.

01-Basic
--------
- SingleFile.zip       : One file (Smart extracts loose; Folder wraps).
- SingleFolder.zip     : One top-level folder (Smart keeps AlbumFolder).
- MultiItems.zip       : Four loose files (Smart wraps; Here extracts loose).
- Sample.7z            : Multi-item 7-Zip archive.
- Bundle.tar.gz        : Compressed tarball (.tar.gz).

02-Passwords
------------
- SavedPw-Zip.zip      : AES-256 ZIP. Password: `hodoku-test` (good one to save in Settings).
- SavedPw-7z.7z        : 7-Zip archive. Password: `hodoku-test`.
- PromptPw-Zip.zip     : AES-256 ZIP. Password: `ask-me-123` (leave unsaved to trigger prompt).
- HiddenNames-7z.7z    : 7-Zip with hidden names (-mhe=on). Password: `ask-me-123`.
- rar5-psw.rar         : RAR 5 encrypted files (names shown). Password: `password`.
- rar5-hpsw.rar        : RAR 5 encrypted headers (names hidden). Password: `password`.
- rar3-comment-hpsw.rar: RAR 3 encrypted headers + comment. Password: `password`.

03-Split
--------
- Split7z.7z.001..003  : 3-part 7-Zip split archive (~260 KB payload).
- rar5-vols.part1..3   : 3-part RAR 5 archive (`vols/bigfile.txt`, `vols/smallfile.txt`).
- rar3-old.rar/.r00/.r01: 3-part legacy-named RAR 3 archive.
- missing.part1.rar    : Incomplete split archive (missing part 2) to test error prompt.

04-Conflicts
------------
- ConflictFirst.zip    : Extract first (`Collision.txt` + `ConflictFolder\inside.txt`).
- ConflictSecond.zip   : Extract second into same folder to test Replace/Skip/Keep Both/Apply to All.

05-EdgeCases
------------
- ShiftJIS-Names.zip   : Legacy CP932 filename `音声/表現テスト.txt` (contains `0x5C` trail byte).
- ClutterAndNested.zip : Skips `__MACOSX`, `Thumbs.db`, `.DS_Store`; keeps `desktop.ini` & `Nested.zip`.
- Damaged.zip          : Corrupt bytes to test error handling / error notifications.

06-Speed-and-Delay
------------------
- Quick-10KB.zip       : Finishes well under 1 s (silent quick-job right-click test).
- Slow-Large-160MB.zip : 4 x 40 MB entries (parallel large ZIP, taskbar progress, window delay).
- ManySmall-2500.zip   : 2,500 x 2 KB entries (slow under Defender for Pause/Resume/Cancel/delay).
'@
Set-Content -LiteralPath (Join-Path $Root 'README.txt') -Value $readme -Encoding utf8

Write-Host "Done. Created/copied: $Created, already present: $Skipped. Location: $Root"
