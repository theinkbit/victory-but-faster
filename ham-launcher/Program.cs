using System.Runtime.InteropServices;
using System.Text.Json.Nodes;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

namespace HamLauncher;

static class Program
{
    [STAThread]
    static void Main()
    {
        Application.SetHighDpiMode(HighDpiMode.PerMonitorV2);
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        Application.Run(new MainForm());
    }
}

sealed class MainForm : Form
{
    const string Host = "https://ham.launcher/";
    static readonly Color DarkBack = Color.FromArgb(0x12, 0x12, 0x13);
    static readonly Color LightBack = Color.FromArgb(0xEE, 0xEE, 0xF0);

    readonly WebView2 web = new() { Dock = DockStyle.Fill };
    readonly Backend backend;

    public MainForm()
    {
        backend = new Backend(Send, ApplyTheme);
        Text = "VIctory";
        AutoScaleMode = AutoScaleMode.Dpi;
        AutoScaleDimensions = new SizeF(96f, 96f);
        ClientSize = new Size(1320, 900);
        MinimumSize = new Size(900, 640);
        StartPosition = FormStartPosition.CenterScreen;
        var dark = backend.Settings.Theme != "light";
        BackColor = dark ? DarkBack : LightBack;
        web.DefaultBackgroundColor = BackColor;
        Controls.Add(web);
        try { Icon = Icon.ExtractAssociatedIcon(Environment.ProcessPath!); } catch { }
        Load += async (_, _) => await InitAsync();
        FormClosing += (_, _) => backend.Shutdown();
    }

    protected override void OnHandleCreated(EventArgs e)
    {
        base.OnHandleCreated(e);
        ApplyTheme(backend.Settings.Theme);
    }

    async Task InitAsync()
    {
        try
        {
            var env = await CoreWebView2Environment.CreateAsync(null, Paths.WebViewData);
            await web.EnsureCoreWebView2Async(env);
        }
        catch (WebView2RuntimeNotFoundException)
        {
            MessageBox.Show(this, "The Microsoft Edge WebView2 Runtime is not installed.", "VIctory",
                MessageBoxButtons.OK, MessageBoxIcon.Error);
            Close();
            return;
        }
        var core = web.CoreWebView2;
        core.Settings.IsStatusBarEnabled = false;
        core.Settings.AreDefaultContextMenusEnabled = Environment.GetEnvironmentVariable("HAM_LAUNCHER_DEVTOOLS") == "1";
        core.Settings.AreDevToolsEnabled = core.Settings.AreDefaultContextMenusEnabled;
        core.Settings.IsGeneralAutofillEnabled = false;
        core.Settings.IsPasswordAutosaveEnabled = false;
        core.AddWebResourceRequestedFilter(Host + "*", CoreWebView2WebResourceContext.All);
        core.WebResourceRequested += (_, e) =>
        {
            var path = new Uri(e.Request.Uri).AbsolutePath.TrimStart('/');
            if (path.Length == 0) path = "index.html";
            var stream = typeof(MainForm).Assembly.GetManifestResourceStream("web/" + path);
            e.Response = stream is null
                ? core.Environment.CreateWebResourceResponse(null, 404, "Not Found", "")
                : core.Environment.CreateWebResourceResponse(stream, 200, "OK",
                    "Content-Type: " + Mime(path) + "\r\nCache-Control: no-store");
        };
        core.NewWindowRequested += (_, e) => e.Handled = true;
        core.WebMessageReceived += (_, e) => backend.Handle(e.WebMessageAsJson);
        core.Navigate(Host + "index.html");
    }

    static string Mime(string path) => Path.GetExtension(path).ToLowerInvariant() switch
    {
        ".html" => "text/html; charset=utf-8",
        ".css" => "text/css; charset=utf-8",
        ".js" => "text/javascript; charset=utf-8",
        ".svg" => "image/svg+xml",
        _ => "application/octet-stream",
    };

    void Send(JsonObject message)
    {
        if (IsDisposed) return;
        if (InvokeRequired)
        {
            try { BeginInvoke(() => Send(message)); } catch (InvalidOperationException) { }
            return;
        }
        web.CoreWebView2?.PostWebMessageAsJson(message.ToJsonString());
    }

    void ApplyTheme(string theme)
    {
        if (InvokeRequired) { BeginInvoke(() => ApplyTheme(theme)); return; }
        var dark = theme != "light";
        BackColor = dark ? DarkBack : LightBack;
        if (!IsHandleCreated) return;
        int on = dark ? 1 : 0;
        DwmSetWindowAttribute(Handle, 20, ref on, sizeof(int));
        var c = BackColor;
        int caption = c.R | (c.G << 8) | (c.B << 16);
        DwmSetWindowAttribute(Handle, 35, ref caption, sizeof(int));
        int text = dark ? 0x00E4E4E4 : 0x00202020;
        DwmSetWindowAttribute(Handle, 36, ref text, sizeof(int));
    }

    [DllImport("dwmapi.dll")]
    static extern int DwmSetWindowAttribute(IntPtr hwnd, int attribute, ref int value, int size);
}
