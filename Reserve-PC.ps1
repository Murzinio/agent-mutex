#requires -Version 7.0
using namespace System.Windows
using namespace System.Windows.Controls
using namespace System.Windows.Threading

param([switch]$TrayOnly)
$ErrorActionPreference = 'Stop'
# Use WM_POINTER for touch on secondary displays. WPF caches this at startup.
[AppContext]::SetSwitch('Switch.System.Windows.Input.Stylus.EnablePointerSupport', $true)
Add-Type -AssemblyName WindowsBase, PresentationFramework, System.Windows.Forms
# Draw a padlock at tray size. Clone before freeing the temporary native handle.
Add-Type -Namespace AgentMutexTray -Name IconHandle -MemberDefinition '
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    public static extern bool DestroyIcon(System.IntPtr icon);'
function New-LockIcon([string]$color)
{
    $bmp = [Drawing.Bitmap]::new(32, 32)
    $g = [Drawing.Graphics]::FromImage($bmp)
    $pen = [Drawing.Pen]::new([Drawing.Color]::White, 3)
    $brush = [Drawing.SolidBrush]::new([Drawing.Color]::FromName($color))
    try
    {
        $g.SmoothingMode = 'AntiAlias'
        $g.FillEllipse($brush, 0, 0, 32, 32)
        $g.DrawArc($pen, 10, 6, 12, 14, 180, 180)
        $g.FillRectangle([Drawing.Brushes]::White, 7, 13, 18, 12)
        $g.FillRectangle($brush, 14, 16, 4, 6)
        $handle = $bmp.GetHicon()
        try
        {
            [Drawing.Icon]::FromHandle($handle).Clone()
        }
        finally
        {
            [void][AgentMutexTray.IconHandle]::DestroyIcon($handle)
        }
    }
    finally
    {
        $g.Dispose(); $bmp.Dispose(); $pen.Dispose(); $brush.Dispose()
    }
}
$title = 'AgentMutex'
. "$PSScriptRoot/LockPosition.ps1"
$helper = Join-Path $PSScriptRoot 'Invoke-AgentMutex.ps1'
$created = $false
$reopen = [Threading.EventWaitHandle]::new($false, 'AutoReset', 'Local\AgentMutexShow', [ref]$created)
if (!$created)
{
    if (!$TrayOnly)
    {
        [void]$reopen.Set()
    }
    $reopen.Dispose()
    return
}

# One event loop, including while the synchronous helper owns the file handle.
$state = @{ mode = 'idle'; exit = $false }
$frame = [DispatcherFrame]::new()
$timer = [DispatcherTimer]::new()
function Show-LockWindow
{
    $window.Show()
    $window.WindowState = 'Normal'
    try
    {
        $handle = [System.Windows.Interop.WindowInteropHelper]::new($window).Handle
        if (!$state.moveHook)
        {
            $state.moveHook = [System.Windows.Interop.HwndSourceHook] {
                param($hwnd, $message, $wParam, $lParam, [ref]$handled)
                # WM_EXITSIZEMOVE avoids overwriting the preference during display changes.
                if ($message -eq 0x0232 -and $window.WindowState -eq 'Normal')
                {
                    try
                    {
                        Save-LockPosition $hwnd
                    }
                    catch
                    {
                        $hint.Text = 'Could not save the window position.'
                    }
                }
                return [IntPtr]::Zero
            }
            [System.Windows.Interop.HwndSource]::FromHwnd($handle).AddHook($state.moveHook)
        }
        Restore-LockPosition $handle
    }
    catch
    {
        $hint.Text = 'Could not restore the window position.'
    }
    [void]$window.Activate()
    $frame.Continue = $false
}
function Wait-LockEvent([int]$milliseconds)
{
    $frame.Continue = $true
    $timer.Interval = [TimeSpan]::FromMilliseconds($milliseconds)
    $timer.Start()
    try
    {
        [Dispatcher]::PushFrame($frame)
    }
    finally
    {
        $timer.Stop()
    }
    if ($reopen.WaitOne(0))
    {
        Show-LockWindow
    }
}
function Set-LockView($caption, $color, $label, $metadata, $action)
{
    $heading.Text = $caption
    $heading.Foreground = $color
    $tray.Icon = $icons[$color]
    $detail.Text = $label
    $info.Text = $metadata
    $button.Content = $action
    $tip = "$title | $caption"
    if ($metadata)
    {
        $tip += " | $label"
    }
    $tray.Text = $tip.Substring(0, [Math]::Min(120, $tip.Length))
}
function Update-WaitingList
{
    $requests = @(& $helper -Queue)
    $queueHeading.Text = "Queue  ·  $($requests.Count)"
    $rows = for ($index = 0; $index -lt $requests.Count; $index++)
    {
        $request = $requests[$index]
        $elapsed = [datetime]::UtcNow - ([datetime]$request.queuedUtc).ToUniversalTime()
        $minutes = [Math]::Max(0, [int][Math]::Floor($elapsed.TotalMinutes))
        $seconds = [Math]::Max(0, $elapsed.Seconds)
        $name = ($request.owner -replace '\s+', ' ').Trim()
        '{0}.  {1}   ·   {2}:{3:00}' -f ($index + 1), $name, $minutes, $seconds
    }
    $queueText.Text = if ($requests.Count)
    {
        $rows -join "`n"
    }
    else
    {
        'No pending requests'
    }
}
function Update-LockView
{
    Update-WaitingList
    $result = & $helper -Status
    if ($result -eq 'FREE')
    {
        if ($state.mode -eq 'waiting')
        {
            Set-LockView 'Waiting for the lock' 'DarkGoldenrod' 'Trying to acquire the lock…' '' 'Cancel request'
            return
        }
        Set-LockView 'Available' 'ForestGreen' 'No test holds the GPU and window-focus lock.' '' 'Lock for me'
        return
    }
    $label = 'Owner unavailable'
    $metadata = ''
    try
    {
        $holder = $result.Substring(5) | ConvertFrom-Json
        $label = $holder.owner
        if ($holder.queued)
        {
            $metadata = 'Waiting for handoff'
        }
        else
        {
            $since = ([datetime]$holder.startedUtc).ToLocalTime().ToString('g')
            $metadata = "Since $since   ·   PID $($holder.pid)"
        }
    }
    catch
    {
    } # A writer may still be publishing its label.
    if ($state.mode -eq 'waiting')
    {
        Set-LockView 'Waiting for the lock' 'DarkGoldenrod' $label $metadata 'Cancel request'
    }
    else
    {
        Set-LockView 'In use' 'Firebrick' $label $metadata 'Lock when free'
    }
}

try
{
    $tray = [System.Windows.Forms.NotifyIcon]::new()
    $icons = @{}
    foreach ($color in 'ForestGreen', 'DarkGoldenrod', 'Firebrick', 'RoyalBlue')
    {
        $icons[$color] = New-LockIcon $color
    }
    $tray.Icon = $icons.ForestGreen
    $tray.Text = $title
    $menu = [System.Windows.Forms.ContextMenuStrip]::new()
    $openItem = $menu.Items.Add('Open AgentMutex')
    $exitItem = $menu.Items.Add('Exit and release')
    $tray.ContextMenuStrip = $menu
    $openItem.Add_Click({ Show-LockWindow })
    $tray.Add_MouseClick({ param($sender, $eventArgs)
            if ($eventArgs.Button -eq 'Left')
            {
                Show-LockWindow
            }
        })
    $exitItem.Add_Click({ $state.exit = $true; $frame.Continue = $false })

    $window = [Window]::new()
    $window.Title = $title
    $window.WindowStartupLocation = 'CenterScreen'
    $window.ResizeMode = 'CanMinimize'
    $window.Width = 390
    $window.SizeToContent = 'Height'
    $panel = [StackPanel]::new()
    $panel.Margin = '24'
    $window.Content = $panel
    $heading = [TextBlock]::new()
    $heading.FontSize = 23
    $heading.FontWeight = 'SemiBold'
    $detail = [TextBlock]::new()
    $detail.TextWrapping = 'Wrap'
    $detail.FontSize = 15
    $detail.Margin = '0,10,0,4'
    $info = [TextBlock]::new()
    $info.Opacity = 0.75
    $queueHeading = [TextBlock]::new()
    $queueHeading.Margin = '0,16,0,4'
    $queueHeading.FontWeight = 'SemiBold'
    $queueHeading.FontSize = 14
    $queueText = [TextBlock]::new()
    $queueText.TextWrapping = 'Wrap'
    $queueText.FontSize = 14
    $queueText.LineHeight = 22
    $queueScroll = [ScrollViewer]::new()
    $queueScroll.VerticalScrollBarVisibility = 'Auto'
    $queueScroll.PanningMode = 'VerticalOnly'
    $queueScroll.Height = 88
    $queueScroll.Content = $queueText
    $button = [Button]::new()
    $button.Margin = '0,20,0,4'
    $button.MinHeight = 44
    $button.Padding = '12,8'
    $button.FontSize = 14
    $settingsKey = 'HKEY_CURRENT_USER\Software\AgentMutex'
    $pin = [CheckBox]::new()
    $pin.Content = 'Always on top'
    $pin.MinHeight = 44
    $pin.VerticalContentAlignment = 'Center'
    $pin.Background = 'Transparent'
    $pin.FontSize = 14
    $pin.Padding = '6,0,0,0'
    $pin.Margin = '0,0,0,6'
    $pin.IsChecked = [Microsoft.Win32.Registry]::GetValue($settingsKey, 'Topmost', 0) -eq 1
    $window.Topmost = $pin.IsChecked
    $pin.Add_Click({
            $window.Topmost = $pin.IsChecked
            try
            {
                [Microsoft.Win32.Registry]::SetValue($settingsKey, 'Topmost', [int]$window.Topmost)
            }
            catch
            {
                $hint.Text = 'Could not save this preference. It applies until exit.'
            }
        })
    $hint = [TextBlock]::new()
    $hint.Text = 'Close to hide in the tray. This keeps your lock.'
    $hint.Opacity = 0.75
    foreach ($control in $heading, $detail, $info, $queueHeading, $queueScroll, $button, $pin, $hint)
    {
        [void]$panel.Children.Add($control)
    }
    $window.Add_Closing({ param($sender, $eventArgs)
            if (!$state.exit)
            {
                $eventArgs.Cancel = $true; $window.Hide()
            }
        })
    $window.Add_StateChanged({ if ($window.WindowState -eq 'Minimized')
            {
                $window.Hide()
            } })
    $button.Add_Click({
            $state.mode = if ($state.mode -eq 'idle')
            {
                'waiting'
            }
            else
            {
                'idle'
            }
            $frame.Continue = $false
        })
    # Handle a tap even when the tablet doesn't promote it to a mouse click.
    foreach ($target in $button, $pin)
    {
        # Windows can also send a mouse press before or after TouchUp.
        $target.Add_PreviewMouseDown({ param($sender, $e)
                if ($e.StylusDevice.TabletDevice.Type -eq 'Touch')
                {
                    $e.Handled = $true
                }
            })
        $target.Add_PreviewTouchDown({ param($sender, $e)
                $e.Handled = $true
                if (!$state.touch -and $sender.CaptureTouch($e.TouchDevice))
                {
                    $state.touch = $e.TouchDevice
                }
            })
        $target.Add_LostTouchCapture({ param($sender, $e)
                if ($state.touch -eq $e.TouchDevice)
                {
                    $state.touch = $null
                }
            })
        $target.Add_PreviewTouchUp({ param($sender, $e)
                $e.Handled = $true
                if ($state.touch -ne $e.TouchDevice -or $e.TouchDevice.Captured -ne $sender)
                {
                    return
                }
                $point = $e.GetTouchPoint($sender).Position
                [void]$sender.ReleaseTouchCapture($e.TouchDevice)
                if (![Rect]::new($sender.RenderSize).Contains($point))
                {
                    return
                }
                # Raising Click alone skips CheckBox.OnToggle.
                if ($sender -eq $pin)
                {
                    $pin.IsChecked = !$pin.IsChecked
                }
                $sender.RaiseEvent([RoutedEventArgs]::new([Button]::ClickEvent, $sender))
            })
    }
    $timer.Add_Tick({ $frame.Continue = $false })
    Update-LockView
    $tray.Visible = $true
    if (!$TrayOnly)
    {
        Show-LockWindow
    }
    while (!$state.exit)
    {
        if ($state.mode -eq 'waiting')
        {
            & $helper -Owner 'Manual / PC in use' -OnWait {
                Update-LockView
                Wait-LockEvent 250
                return (!$state.exit -and $state.mode -eq 'waiting')
            } -Run {
                $state.mode = 'held'
                Set-LockView 'Locked for you' 'RoyalBlue' 'Manual / PC in use' "Since $(Get-Date -Format g)   ·   PID $PID" 'Release lock'
                while (!$state.exit -and $state.mode -eq 'held')
                {
                    Update-WaitingList
                    Wait-LockEvent 500
                }
            }
            continue
        }
        Update-LockView
        Wait-LockEvent 1000
    }
}
catch
{
    if ($lockLauncherHandlesErrors)
    {
        throw
    }
    [void][MessageBox]::Show("AgentMutex stopped.`n$($_.Exception.Message)", $title, 'OK', 'Error')
    throw
}
finally
{
    $state.exit = $true
    if ($tray)
    {
        $tray.Dispose()
    }
    if ($menu)
    {
        $menu.Dispose()
    }
    foreach ($icon in $icons.Values)
    {
        $icon.Dispose()
    }
    if ($window)
    {
        $window.Close()
    }
    $reopen.Dispose()
}
