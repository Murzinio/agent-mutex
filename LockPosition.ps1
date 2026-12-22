# Work in native window coordinates, keeping the offset relative to the monitor.
Add-Type -Namespace AgentMutexTray -Name Placement -MemberDefinition '
    public struct RECT { public int Left, Top, Right, Bottom; }
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    public static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int w, int h, uint flags);'

function Save-LockPosition([IntPtr]$handle)
{
    $rect = [AgentMutexTray.Placement+RECT]::new()
    if (![AgentMutexTray.Placement]::GetWindowRect($handle, [ref]$rect))
    {
        return
    }
    $screen = [Windows.Forms.Screen]::FromHandle($handle)
    $area = $screen.WorkingArea
    $position = @{ Display = $screen.DeviceName; X = $rect.Left - $area.X; Y = $rect.Top - $area.Y }
    [Microsoft.Win32.Registry]::SetValue($settingsKey, 'Position', ($position | ConvertTo-Json -Compress))
}

function Restore-LockPosition([IntPtr]$handle)
{
    $saved = [Microsoft.Win32.Registry]::GetValue($settingsKey, 'Position', $null)
    if (!$saved)
    {
        return
    }
    $position = $saved | ConvertFrom-Json
    $screen = [Windows.Forms.Screen]::AllScreens | Where-Object DeviceName -eq $position.Display | Select-Object -First 1
    $rect = [AgentMutexTray.Placement+RECT]::new()
    if (![AgentMutexTray.Placement]::GetWindowRect($handle, [ref]$rect))
    {
        return
    }

    $width = $rect.Right - $rect.Left
    $height = $rect.Bottom - $rect.Top
    if ($screen)
    {
        $area = $screen.WorkingArea
        $x = [Math]::Clamp([int]$position.X, 0, [Math]::Max(0, $area.Width - $width))
        $y = [Math]::Clamp([int]$position.Y, 0, [Math]::Max(0, $area.Height - $height))
    }
    else
    {
        $area = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea
        $x = [Math]::Max(0, [int](($area.Width - $width) / 2))
        $y = [Math]::Max(0, [int](($area.Height - $height) / 2))
    }
    # Preserve size, z-order and activation.
    if (![AgentMutexTray.Placement]::SetWindowPos($handle, [IntPtr]::Zero, ($area.X + $x), ($area.Y + $y), 0, 0, 0x15))
    {
        throw 'Could not restore the window position.'
    }
}
