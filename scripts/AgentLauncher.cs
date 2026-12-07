using System;
using System.Diagnostics;
using System.IO;
using System.Windows.Forms;

internal static class AgentLauncher
{
    [STAThread]
    private static void Main(string[] args)
    {
        bool connect = args.Length == 1 &&
            (string.Equals(args[0], "chatfc27://connect", StringComparison.OrdinalIgnoreCase) ||
             string.Equals(args[0], "chatfc27://connect/", StringComparison.OrdinalIgnoreCase));
        if (args.Length != 0 && !connect)
            return;

        string folder = AppDomain.CurrentDomain.BaseDirectory;
        string script = Path.Combine(folder, "ChatFC27.ps1");
        string powerShell = Path.Combine(Environment.SystemDirectory, @"WindowsPowerShell\v1.0\powershell.exe");

        try
        {
            if (!File.Exists(script))
                throw new FileNotFoundException();

            using (Process.Start(new ProcessStartInfo
            {
                FileName = powerShell,
                Arguments = "-NoLogo -NoProfile -STA -ExecutionPolicy Bypass -File \"" + script + "\"" + (connect ? " -ConnectAccount" : ""),
                WorkingDirectory = folder,
                UseShellExecute = false,
                CreateNoWindow = true
            })) { }
        }
        catch (System.ComponentModel.Win32Exception)
        {
            ShowLaunchError();
        }
        catch (FileNotFoundException)
        {
            ShowLaunchError();
        }
    }

    private static void ShowLaunchError()
    {
        MessageBox.Show("Não foi possível abrir o agente. Reinstale o ChatFC27 e tente novamente.",
            "ChatFC27", MessageBoxButtons.OK, MessageBoxIcon.Error);
    }
}
