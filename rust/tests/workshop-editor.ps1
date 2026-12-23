# Exercise the editor bridge using synthetic controls only.
$ErrorActionPreference = 'Stop'
$text = Get-Content -LiteralPath 'src/workshop_editor.ps1' -Raw
$null = [scriptblock]::Create($text)
. ([scriptblock]::Create($text.Substring(0,$text.IndexOf('$editorName ='))))

function New-FakeWindow([string[]]$labels) {
    $items = foreach ($label in $labels) {
        [pscustomobject]@{ Current = [pscustomobject]@{ Name=$label; IsOffscreen=$false; IsEnabled=$true } }
    }
    $window = [pscustomobject]@{ Items=@($items) }
    $window | Add-Member ScriptMethod FindAll {
        param($scope,$filter)
        if ($filter -is [System.Windows.Automation.PropertyCondition]) {
            return ,@($this.Items | Where-Object { $_.Current.Name -eq $filter.Value })
        }
        return ,$this.Items
    }
    return $window
}
function Test-State([string]$expected, [string[]]$labels) {
    $actual = Read-Upload (New-FakeWindow $labels)
    if ($expected -ne $actual) { throw ('Expected ' + $expected + ', got ' + $actual) }
}
Test-State 'menu' @('Workshop')
Test-State 'wrong-item' @('Publish')
Test-State 'review' @('Publish update')
Test-State 'upload 42' @('Uploading to Steam','42%')
Test-State 'upload 100' @('Uploading to Steam','100%')
Test-State 'complete' @('Uploading to Steam','Upload successful. Review pending.')
Test-State 'error' @('Uploading to Steam','Steam has encountered the following error')
Test-State 'wrong-item' @('Uploading to Steam','Creating Workshop Item...')
foreach ($button in @('Publish','Publish update','OK')) {
    $blocked = $false
    try { Invoke-Navigation (New-FakeWindow @()) $button }
    catch [System.Management.Automation.ParameterBindingException] { $blocked = $true }
    if (!$blocked) { throw ('Unexpected navigation target ' + $button) }
}
Write-Output 'All simulated editor states and navigation restrictions passed.'
