# Windows accessibility bridge. No keystrokes, coordinates or upload actions.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
$element = [System.Windows.Automation.AutomationElement]
$scope = [System.Windows.Automation.TreeScope]
$condition = [System.Windows.Automation.Condition]
$invoke = [System.Windows.Automation.InvokePattern]::Pattern

function Find-VisibleControl($window, [string]$name) {
    $filter = [System.Windows.Automation.PropertyCondition]::new($element::NameProperty, $name)
    $found = $window.FindAll($scope::Descendants, $filter)
    if ($found.Count -eq 1 -and !$found[0].Current.IsOffscreen) { return $found[0] }
}

function Invoke-Navigation($window, [ValidateSet('Wallpaper Editor','Workshop','Share Wallpaper on Workshop')][string]$name) {
    $control = Find-VisibleControl $window $name
    $pattern = $null
    if ($control -and $control.Current.IsEnabled -and $control.TryGetCurrentPattern($invoke, [ref]$pattern)) {
        $pattern.Invoke()
        return $true
    }
    return $false
}

function Search-Project($window) {
    if (!(Find-VisibleControl $window 'Open Wallpaper')) { return $false }
    $filter = [System.Windows.Automation.PropertyCondition]::new($element::AutomationIdProperty, 'WallpaperSearchFilter')
    $search = $window.FindFirst($scope::Descendants, $filter)
    $value = $null
    if ($search -and !$search.Current.IsOffscreen -and $search.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$value)) {
        if (!$value.Current.Value -and !$value.Current.IsReadOnly) {
            $title = $env:WC_EDITOR_TITLE
            $value.SetValue($title.Substring(0, [Math]::Min(40, $title.Length)))
        }
        return $true
    }
    return $false
}

function Read-Upload($window) {
    if (Find-VisibleControl $window 'Publish update') { return 'review' }
    if (Find-VisibleControl $window 'Publish') { return 'wrong-item' }
    if (!(Find-VisibleControl $window 'Uploading to Steam')) { return 'menu' }
    $items = $window.FindAll($scope::Descendants, $condition::TrueCondition)
    $percent = $null
    foreach ($item in $items) {
        if ($item.Current.IsOffscreen) { continue }
        $label = $item.Current.Name
        if ($label -like 'Upload successful.*') { return 'complete' }
        if ($label -like 'Steam has encountered the following error*') { return 'error' }
        if ($label -eq 'Creating Workshop Item...') { return 'wrong-item' }
        if ($label -match '^(\d{1,3})%$') { $percent = [int]$Matches[1] }
        if ($item.Current.ControlType -eq [System.Windows.Automation.ControlType]::ProgressBar) {
            $value = $null
            if ($item.TryGetCurrentPattern([System.Windows.Automation.RangeValuePattern]::Pattern, [ref]$value)) {
                $percent = [int]$value.Current.Value
            }
        }
    }
    if ($null -ne $percent) { return ('upload ' + $percent) }
    return 'upload'
}

$editorName = $env:WC_EDITOR_TITLE + ' - Wallpaper Editor'
$opened = $false
$searched = $false
$menu = $false
$share = $false
$last = ''
while ($true) {
    $status = 'select'
    try {
        $targets = @()
        $browser = $null
        $picker = $null
        $windows = [System.Windows.Automation.AutomationElement]::RootElement.FindAll($scope::Children, $condition::TrueCondition)
        foreach ($window in $windows) {
            $name = $window.Current.Name
            if (!$name) { continue }
            $match = $name -eq $editorName -or $name.StartsWith($editorName + ' ')
            $isPicker = $name -match '^Wallpaper Editor( [0-9.]+)?$'
            if (!$match -and !$isPicker -and $name -notmatch '^Wallpaper Engine( [0-9.]+)?$') { continue }
            $process = Get-Process -Id $window.Current.ProcessId -ErrorAction SilentlyContinue
            if (!$process -or $process.Path -ne $env:WC_UI_EXE) { continue }
            if ($match) { $targets += $window }
            elseif ($isPicker) { $picker = $window }
            else { $browser = $window }
        }
        if ($targets.Count -eq 1) {
            $opened = $true
            $target = $targets[0]
            $status = Read-Upload $target
            if ($status -ne 'menu') { $share = $true }
            if (!$share) {
                if (Invoke-Navigation $target 'Share Wallpaper on Workshop') { $share = $true }
                elseif (!$menu) { $menu = Invoke-Navigation $target 'Workshop' }
            }
        } elseif ($targets.Count -gt 1) {
            $status = 'ambiguous'
        } elseif ($picker) {
            $opened = $true
            if (!$searched) { $searched = Search-Project $picker }
        } elseif (!$opened -and $browser) {
            $opened = Invoke-Navigation $browser 'Wallpaper Editor'
        }
    } catch { $status = 'manual' }
    if ($status -ne $last) {
        Write-Output $status
        $last = $status
    }
    if ($status -in @('complete','error','wrong-item','ambiguous')) { break }
    Start-Sleep -Milliseconds 1200
}
