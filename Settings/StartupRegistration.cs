using System.IO;
using Microsoft.Win32;

namespace InputDeviceInterceptor.Settings;

public static class StartupRegistration
{
    const string RunKey = @"Software\Microsoft\Windows\CurrentVersion\Run";
    const string ValueName = "InputDeviceInterceptor";

    public static bool IsEnabled()
    {
        using var key = Registry.CurrentUser.OpenSubKey(RunKey);
        return key?.GetValue(ValueName) is string command && command == BuildCommand();
    }

    public static void SetEnabled(bool enabled)
    {
        using var key = Registry.CurrentUser.CreateSubKey(RunKey);
        if (enabled)
            key.SetValue(ValueName, BuildCommand());
        else
            key.DeleteValue(ValueName, throwOnMissingValue: false);
    }

    internal static string BuildCommand()
    {
        string executable = Environment.ProcessPath ?? throw new InvalidOperationException("Cannot locate the app executable.");
        // dotnet <app.dll> needs the assembly argument; published apphosts only need their own path.
        string assembly = typeof(StartupRegistration).Assembly.Location;
        return Path.GetFileNameWithoutExtension(executable).Equals("dotnet", StringComparison.OrdinalIgnoreCase)
            ? $"\"{executable}\" \"{assembly}\" --startup"
            : $"\"{executable}\" --startup";
    }
}
