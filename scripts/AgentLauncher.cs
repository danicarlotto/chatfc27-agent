using System;
using System.IO;
using System.Management.Automation;
using System.Management.Automation.Runspaces;
using System.Reflection;
using System.Threading;
using System.Windows.Forms;

[assembly: AssemblyTitle("ChatFC27")]
[assembly: AssemblyDescription("ChatFC27 tray app for EA SPORTS FC 27 Manager Career")]
[assembly: AssemblyCompany("ChatFC27")]
[assembly: AssemblyProduct("ChatFC27")]
[assembly: AssemblyCopyright("ChatFC27")]
[assembly: AssemblyVersion("2.0.0.0")]
[assembly: AssemblyFileVersion("2.0.0.0")]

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
        if (!File.Exists(script))
        {
            ShowLaunchError();
            return;
        }

        // The tray app runs inside this process. Its worker runspaces read the policy from the
        // process scope, which allows the installed local scripts but not downloaded ones.
        Environment.SetEnvironmentVariable("PSExecutionPolicyPreference", "RemoteSigned");
        Directory.SetCurrentDirectory(folder);

        InitialSessionState state = InitialSessionState.CreateDefault();
        state.ExecutionPolicy = Microsoft.PowerShell.ExecutionPolicy.RemoteSigned;
        using (Runspace runspace = RunspaceFactory.CreateRunspace(state))
        {
            runspace.ApartmentState = ApartmentState.STA;
            runspace.ThreadOptions = PSThreadOptions.UseCurrentThread;
            runspace.Open();
            using (PowerShell shell = PowerShell.Create())
            {
                shell.Runspace = runspace;
                shell.AddCommand(script);
                if (connect)
                    shell.AddParameter("ConnectAccount");
                try
                {
                    shell.Invoke();
                }
                catch (RuntimeException)
                {
                    // The tray app records its own diagnostics; a failure here only ends the process.
                }
            }
        }
    }

    private static void ShowLaunchError()
    {
        MessageBox.Show("Não foi possível abrir o agente. Reinstale o ChatFC27 e tente novamente.",
            "ChatFC27", MessageBoxButtons.OK, MessageBoxIcon.Error);
    }
}
