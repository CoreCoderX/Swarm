// T0.4 spike: hosts the playback harness in the installed WebView2 runtime.
// Usage: WebView2Probe <url> <user-data-dir> [timeout-seconds]
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

namespace SwarmPlaybackProbe;

internal static class Program
{
    [STAThread]
    private static int Main(string[] args)
    {
        if (args.Length < 2)
        {
            Console.Error.WriteLine("usage: WebView2Probe <url> <user-data-dir> [timeout-seconds]");
            return 2;
        }
        var url = args[0];
        var userDataDir = args[1];
        var timeoutSeconds = args.Length > 2 ? int.Parse(args[2], System.Globalization.CultureInfo.InvariantCulture) : 240;
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);

        using var form = new Form
        {
            Text = "Swarm T0.4 WebView2 probe",
            Width = 960,
            Height = 760,
            StartPosition = FormStartPosition.Manual,
            Left = 20,
            Top = 20,
        };
        var webView = new WebView2 { Dock = DockStyle.Fill };
        form.Controls.Add(webView);

        var done = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
        var exitCode = 1;

        form.Load += async (_, _) =>
        {
            try
            {
                Console.WriteLine($"WebView2 runtime: {CoreWebView2Environment.GetAvailableBrowserVersionString()}");
                var env = await CoreWebView2Environment.CreateAsync(null, userDataDir);
                await webView.EnsureCoreWebView2Async(env);
                webView.CoreWebView2.Settings.AreDefaultContextMenusEnabled = false;
                webView.CoreWebView2.Settings.IsStatusBarEnabled = false;
                webView.CoreWebView2.WebMessageReceived += (_, e) =>
                {
                    var message = e.TryGetWebMessageAsString();
                    Console.WriteLine($"web message: {message}");
                    if (message.Contains("\"done\":true", StringComparison.Ordinal))
                    {
                        done.TrySetResult(true);
                    }
                };
                webView.CoreWebView2.NavigationCompleted += (_, e) =>
                {
                    Console.WriteLine($"navigation completed: success={e.IsSuccess} status={e.WebErrorStatus}");
                    if (!e.IsSuccess)
                    {
                        done.TrySetResult(false);
                    }
                };
                webView.CoreWebView2.ProcessFailed += (_, e) =>
                {
                    Console.Error.WriteLine($"webview process failed: {e.ProcessFailedKind}");
                    done.TrySetResult(false);
                };
                webView.Source = new Uri(url);
            }
            catch (Exception ex)
            {
                Console.Error.WriteLine($"startup error: {ex}");
                done.TrySetResult(false);
            }
        };

        using var timer = new System.Windows.Forms.Timer { Interval = timeoutSeconds * 1000 };
        timer.Tick += (_, _) =>
        {
            Console.Error.WriteLine("timeout waiting for harness");
            done.TrySetResult(false);
        };
        timer.Start();

        form.Shown += async (_, _) =>
        {
            var ok = await done.Task;
            exitCode = ok ? 0 : 1;
            form.Close();
        };

        Application.Run(form);
        return exitCode;
    }
}
