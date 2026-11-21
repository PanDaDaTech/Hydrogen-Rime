# Trim the bundled oh-my-rime data to the components Hydrogen-Rime ships.
#
# oh-my-rime's rime_mint depends on radical_pinyin, wubi98_mint and stroke for
# reverse lookup. We only bundle the Mint pinyin scheme plus wubi86, so those
# references have to go as well; otherwise Rime logs missing-dependency errors
# on every deploy and the reverse-lookup keys open empty candidate lists.
#
# Also narrows default.yaml's schema_list to the schemes that actually exist,
# so a fresh deployment does not advertise removed schemes.
#
# Usage: powershell -ExecutionPolicy Bypass -File trim_data.ps1 <data-dir>

param(
  [Parameter(Mandatory = $true)][string]$DataDir
)

$enc = New-Object System.Text.UTF8Encoding($false)

function Read-Text([string]$path) {
  return [System.IO.File]::ReadAllText($path, $enc)
}

function Write-Text([string]$path, [string]$text) {
  [System.IO.File]::WriteAllText($path, $text, $enc)
}

# ---- rime_mint.schema.yaml ------------------------------------------------
$schemaPath = Join-Path $DataDir 'rime_mint.schema.yaml'
if (-not (Test-Path -LiteralPath $schemaPath)) {
  Write-Error "missing schema: $schemaPath"
  exit 1
}
$text = Read-Text $schemaPath

# Drop whole top-level blocks (definition + its indented body).
# Keep it line-based: a dotall match would swallow the rest of the file.
foreach ($block in @('wubi98_mint', 'stroke', 'radical_reverse_lookup', 'reverse_lookup')) {
  $text = [regex]::Replace($text, "(?m)^$block`:\r?\n(?:[ \t]+[^\r\n]*\r?\n|\r?\n)*", "")
}

# Drop dependency entries and segmentor/translator references.
$text = [regex]::Replace($text, '(?m)^[ \t]*-[ \t]+(radical_pinyin|wubi98_mint|stroke)\b.*\r?\n', '')
$text = [regex]::Replace($text, '(?m)^[ \t]*-[ \t]+(affix_segmentor|reverse_lookup_translator)@(wubi98_mint|radical_reverse_lookup|stroke)\b.*\r?\n', '')

# Drop recognizer patterns that point at the removed reverse-lookup tags.
$text = [regex]::Replace($text, '(?m)^[ \t]+(wubi98_mint|stroke|radical_lookup):[ \t]*".*"[ \t]*\r?\n', '')

Write-Text $schemaPath $text
Write-Output "trimmed rime_mint.schema.yaml"

# ---- default.yaml ---------------------------------------------------------
$defaultPath = Join-Path $DataDir 'default.yaml'
if (Test-Path -LiteralPath $defaultPath) {
  $keep = @('rime_mint', 'wubi86_jidian')
  $lines = (Read-Text $defaultPath) -split '\r?\n'
  $inList = $false
  $out = New-Object System.Collections.Generic.List[string]
  foreach ($line in $lines) {
    if ($line -match '^schema_list:[ \t]*$') {
      $inList = $true
      $out.Add($line)
      continue
    }
    if ($inList) {
      if ($line -match '^[^\s#]') { $inList = $false }
      elseif ($line -match '^[ \t]*-[ \t]*schema:[ \t]*(\S+)') {
        if ($keep -contains $Matches[1]) { $out.Add($line) }
        continue
      }
    }
    $out.Add($line)
  }
  Write-Text $defaultPath ($out -join "`r`n")
  Write-Output "trimmed default.yaml schema_list"
}
