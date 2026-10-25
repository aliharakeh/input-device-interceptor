$ErrorActionPreference = 'Stop'
$projectDirectory = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$testDirectory = Join-Path ([System.IO.Path]::GetTempPath()) ('input-interceptor-test-' + [guid]::NewGuid())
New-Item -ItemType Directory $testDirectory | Out-Null
$env:DOTNET_CLI_HOME = Join-Path ([System.IO.Path]::GetTempPath()) 'input-interceptor-dotnet'
if (!$env:NUGET_PACKAGES) { $env:NUGET_PACKAGES = Join-Path $env:USERPROFILE '.nuget/packages' }
$projectReference = [System.Security.SecurityElement]::Escape((Join-Path $projectDirectory 'InputDeviceInterceptor.csproj'))
@"
<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <OutputType>Exe</OutputType>
    <TargetFramework>net10.0-windows10.0.19041.0</TargetFramework>
    <UseWPF>true</UseWPF>
    <UseWindowsForms>true</UseWindowsForms>
    <Nullable>enable</Nullable>
    <NoWarn>WPF0001</NoWarn>
  </PropertyGroup>
  <ItemGroup><ProjectReference Include="$projectReference" /></ItemGroup>
</Project>
"@ | Set-Content (Join-Path $testDirectory 'Smoke.csproj')
@'
using System;
using System.Reflection;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Threading;
using InputDeviceInterceptor;
using InputDeviceInterceptor.Settings;

static class Smoke
{
    static void Check(bool condition, string message)
    {
        if (!condition) throw new Exception(message);
        Console.WriteLine("PASS: " + message);
    }

    [STAThread]
    static int Main()
    {
        var app = new App { ThemeMode = ThemeMode.System };
        var window = new MainWindow();
        // Keep UI checks independent of the user's saved device/driver preferences.
        var touchState = (InputDeviceInterceptor.Mapping.TouchBlockState)typeof(MainWindow)
            .GetField("_touchBlock", BindingFlags.Instance | BindingFlags.NonPublic)!.GetValue(window)!;
        touchState.Collections.Clear();
        app.MainWindow = window;
        int result = 0;
        bool closed = false;
        System.Windows.Forms.NotifyIcon? tray = null;
        window.Closed += (_, _) => closed = true;
        window.Loaded += (_, _) => app.Dispatcher.BeginInvoke(new Action(() =>
        {
            try
            {
                const BindingFlags flags = BindingFlags.Instance | BindingFlags.NonPublic;
                var settings = (AppSettings)typeof(MainWindow).GetField("_settings", flags)!.GetValue(window)!;
                settings.CloseToTray = true;
                tray = (System.Windows.Forms.NotifyIcon)typeof(MainWindow).GetField("_trayIcon", flags)!.GetValue(window)!;
                Check(window.Icon != null && tray.Icon != null && tray.Visible, "Application and tray icons load");
                if (Array.IndexOf(Environment.GetCommandLineArgs(), "--startup") >= 0)
                {
                    Check(!window.IsVisible, "Windows startup launches in the tray");
                    ((System.Windows.Forms.ToolStripMenuItem)tray.ContextMenuStrip!.Items[0]).PerformClick();
                }
                var tabs = (TabControl)window.FindName("Tabs");
                var navigation = (ListBox)window.FindName("Navigation");
                Check(navigation.TranslatePoint(new Point(), window).Y < ((ComboBox)window.FindName("DevicePicker")).TranslatePoint(new Point(), window).Y,
                    "Navigation stays above the device inspector");
                navigation.SelectedIndex = 1;
                Check(tabs.SelectedIndex == 1, "Top navigation opens Mappings");
                navigation.SelectedIndex = 0;
                Check(tabs.SelectedIndex == 0, "Top navigation opens Live log");
                var settingsTab = (TabItem)window.FindName("SettingsTab");
                navigation.SelectedIndex = 2;
                window.UpdateLayout();
                Check(tabs.SelectedItem == settingsTab, "Settings page opens");
                Check(navigation.IsVisible, "Top navigation remains visible on Settings");
                Check(!((ComboBox)window.FindName("DevicePicker")).IsVisible, "Settings page hides the device inspector");
                Check(((CheckBox)window.FindName("StartWithWindowsBox")).IsVisible, "Startup setting is visible");
                Check(((CheckBox)window.FindName("CloseToTrayBox")).IsVisible, "Tray setting is visible");
                var buildCommand = typeof(StartupRegistration).GetMethod("BuildCommand", BindingFlags.Static | BindingFlags.NonPublic)!;
                string command = (string)buildCommand.Invoke(null, null)!;
                Check(command.StartsWith("\"") && command.EndsWith("\" --startup"), "Startup command quotes the executable and requests tray launch");
                window.Close();
                Check(!window.IsVisible && !closed && tray.Visible, "Close hides to tray without ending the app");
                ((System.Windows.Forms.ToolStripMenuItem)tray.ContextMenuStrip!.Items[0]).PerformClick();
                Check(window.IsVisible, "Tray Open restores the window");
                string mode = Environment.GetEnvironmentVariable("INTERCEPTOR_SMOKE_MODE") ?? "tray";
                if (mode == "close")
                {
                    settings.CloseToTray = false;
                    window.Close();
                }
                else if (mode == "button")
                    typeof(MainWindow).GetMethod("Quit_Click", flags)!.Invoke(window, new object[] { window, new RoutedEventArgs() });
                else
                    ((System.Windows.Forms.ToolStripMenuItem)tray.ContextMenuStrip.Items[2]).PerformClick();
            }
            catch (Exception ex)
            {
                Console.Error.WriteLine(ex);
                result = 1;
                app.Shutdown();
            }
        }), DispatcherPriority.ApplicationIdle);
        app.Run(window);
        if (result == 0)
        {
            try { Check(closed && tray != null && !tray.Visible, "Exit closes the app and removes its tray icon"); }
            catch (Exception ex) { Console.Error.WriteLine(ex); result = 1; }
        }
        return result;
    }
}
'@ | Set-Content (Join-Path $testDirectory 'Program.cs')
dotnet run --project (Join-Path $testDirectory 'Smoke.csproj') -p:NuGetAudit=false --ignore-failed-sources
if ($LASTEXITCODE -ne 0) { throw 'Application smoke checks failed.' }
try {
    foreach ($mode in @('button', 'close')) {
        $env:INTERCEPTOR_SMOKE_MODE = $mode
        Write-Output "Checking exit mode: $mode (with Windows startup launch)"
        dotnet run --no-build --project (Join-Path $testDirectory 'Smoke.csproj') -- --startup
        if ($LASTEXITCODE -ne 0) { throw "Application smoke checks failed: $mode" }
    }
} finally { Remove-Item Env:INTERCEPTOR_SMOKE_MODE -ErrorAction SilentlyContinue }
