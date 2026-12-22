# Lists the top-level UIA windows of KakaoTalkUI.exe and their elements to a small depth, to see
# what the Qt6 build shows while logged out. One-off diagnostic for the login screen (#14); read only.
param([int]$Depth = 3)
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$root = [System.Windows.Automation.AutomationElement]::RootElement
$walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
$pids = @(Get-Process KakaoTalkUI -ErrorAction SilentlyContinue | ForEach-Object { $_.Id })
"pids: $($pids -join ',')"
function Show-Node($el, $level) {
    $c = $el.Current
    $pad = '  ' * $level
    $rect = $c.BoundingRectangle
    "$pad[$($c.ControlType.ProgrammaticName)] class=$($c.ClassName) name=$($c.Name) enabled=$($c.IsEnabled) offscreen=$($c.IsOffscreen) rect=$([int]$rect.X),$([int]$rect.Y),$([int]$rect.Width),$([int]$rect.Height)"
    if ($level -ge $Depth) { return }
    $child = $walker.GetFirstChild($el)
    while ($child -ne $null) {
        Show-Node $child ($level + 1)
        $child = $walker.GetNextSibling($child)
    }
}
$top = $walker.GetFirstChild($root)
while ($top -ne $null) {
    if ($pids -contains $top.Current.ProcessId) {
        "hwnd=$($top.Current.NativeWindowHandle)"
        Show-Node $top 0
    }
    $top = $walker.GetNextSibling($top)
}
