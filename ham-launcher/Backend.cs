using System.Diagnostics;
using System.Globalization;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.RegularExpressions;

namespace HamLauncher;

static class Paths
{
    public static readonly string LocalAppData = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
    public static readonly string Home = Path.Combine(LocalAppData, "VIctory", "ham-launcher");
    public static readonly string WebViewData = Path.Combine(Home, "webview");
    public static readonly string ProfilesFile = Path.Combine(Home, "profiles.json");
    public static readonly string SettingsFile = Path.Combine(Home, "settings.json");
    public static readonly string Backups = Path.Combine(Home, "backups");
    public static readonly string LaunchScript = Path.Combine(Home, "last-launch.ps1");
}

sealed class Settings
{
    public string GameExe { get; set; } = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), "Downloads", "GTA6-XBSX-DECO", "game_scarlett_master.exe");
    public string VictoryExe { get; set; } = @"D:\VIctory-trustno1\target-hamup\release\victory.exe";
    public string PlayScript { get; set; } = @"D:\VIctory-trustno1\scripts\play-foxhound.ps1";
    public string MenuSettings { get; set; } = @"D:\VIctory-trustno1\victory-settings.txt";
    public string Worktree { get; set; } = @"D:\VIctory-trustno1-hamup";
    public string LogsDir { get; set; } = Path.Combine(Paths.LocalAppData, "VIctory", "logs");
    public string CacheDir { get; set; } = Path.Combine(Paths.LocalAppData, "VIctory", "cache", "pipelines");
    public string Theme { get; set; } = "dark";
    public bool SidebarCollapsed { get; set; }
    public Dictionary<string, bool> Sections { get; set; } = new();
}

sealed class SwitchEntry
{
    public string Key { get; set; } = "";
    public string Value { get; set; } = "";
    public bool On { get; set; } = true;
}

sealed class Profile
{
    public string Id { get; set; } = "";
    public string Name { get; set; } = "";
    public string Preset { get; set; } = "series-s";
    public string Dlss { get; set; } = "quality";
    public List<SwitchEntry> Switches { get; set; } = new();
}

sealed class ProfileStore
{
    public string Selected { get; set; } = "";
    public List<Profile> Profiles { get; set; } = new();

    static readonly (string Key, string Value)[] Everyday =
    {
        ("VICTORY_BARRIER_PRECISE", "1"), ("VICTORY_BARRIER_BUFFERS", "1"), ("VICTORY_TWIN_CACHE", "1"),
        ("VICTORY_VIEW_CACHE_SHARED", "1"), ("VICTORY_UNDER_NARROW", "1"), ("VICTORY_STEPS_OFF", "1"),
        ("VICTORY_REFRESH_PREFILTER", "1"), ("VICTORY_PLACED_READS", "1"), ("VICTORY_JOIN_WIDE", "1"),
        ("VICTORY_CLAMP_BATCH", "1"), ("VICTORY_AVX2_RUNS", "1"), ("VICTORY_THIN_THREADS", "4"),
        ("VICTORY_TITLE_WRITE_RANGE", "1"), ("VICTORY_DYNAMIC_WAIT", "1"), ("VICTORY_DYNAMIC_WAIT_MS", "30"),
        ("VICTORY_PORT_GUARD", "1"), ("VICTORY_PORT_DESCRIPTORS", "1"), ("VICTORY_PIPELINE_WAIT_MS", "16"),
        ("VICTORY_FILL_TITLE", "1"),
    };

    public static ProfileStore Default()
    {
        List<SwitchEntry> Switches() => Everyday.Select(s => new SwitchEntry { Key = s.Key, Value = s.Value }).ToList();
        return new ProfileStore
        {
            Selected = "everyday",
            Profiles =
            {
                new Profile { Id = "everyday", Name = "Everyday (Series S)", Preset = "series-s", Switches = Switches() },
                new Profile { Id = "series-x", Name = "Series X 1080", Preset = "series-x-1080", Switches = Switches() },
            },
        };
    }
}

sealed partial class Backend
{
    static readonly JsonSerializerOptions Json = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.CamelCase,
        WriteIndented = true,
    };

    static readonly string[] CacheFiles = { "host-pipelines.bin", "early-pipelines.txt", "slow-pipelines.txt" };
    static readonly string[] DlssModes = { "off", "dlaa", "quality", "balanced", "performance" };

    readonly Action<JsonObject> send;
    readonly Action<string> applyTheme;
    readonly object gate = new();
    readonly Dictionary<string, (long Size, DateTime Time, JsonObject Info)> logCache = new();
    Process? warm;
    int logScan;

    public Settings Settings { get; private set; }
    ProfileStore store;

    public Backend(Action<JsonObject> send, Action<string> applyTheme)
    {
        this.send = send;
        this.applyTheme = applyTheme;
        Directory.CreateDirectory(Paths.Home);
        Settings = Load<Settings>(Paths.SettingsFile) ?? new Settings();
        store = Load<ProfileStore>(Paths.ProfilesFile) ?? ProfileStore.Default();
        if (store.Profiles.Count == 0) store = ProfileStore.Default();
        if (!File.Exists(Paths.ProfilesFile)) Save(Paths.ProfilesFile, store);
        if (!File.Exists(Paths.SettingsFile)) Save(Paths.SettingsFile, Settings);
    }

    static T? Load<T>(string path) where T : class
    {
        try { return File.Exists(path) ? JsonSerializer.Deserialize<T>(File.ReadAllText(path), Json) : null; }
        catch { return null; }
    }

    static void Save<T>(string path, T value)
    {
        var tmp = path + ".tmp";
        File.WriteAllText(tmp, JsonSerializer.Serialize(value, Json));
        File.Move(tmp, path, true);
    }

    static JsonNode? ToNode<T>(T value) => JsonSerializer.SerializeToNode(value, Json);

    public void Shutdown()
    {
        try { if (warm is { HasExited: false }) warm.Kill(true); } catch { }
    }

    // ---- messages -------------------------------------------------------------------------------------------

    public void Handle(string raw)
    {
        JsonObject msg;
        try { msg = JsonNode.Parse(raw)!.AsObject(); }
        catch { return; }
        var type = (string?)msg["type"] ?? "";
        var id = msg["reqId"]?.GetValue<int>() ?? 0;
        Task.Run(() =>
        {
            try { Reply(id, Dispatch(type, msg)); }
            catch (Exception e) { send(new JsonObject { ["type"] = "reply", ["reqId"] = id, ["ok"] = false, ["error"] = e.Message }); }
        });
    }

    void Reply(int id, JsonNode? data) =>
        send(new JsonObject { ["type"] = "reply", ["reqId"] = id, ["ok"] = true, ["data"] = data });

    void Event(string type, JsonObject body)
    {
        body["type"] = type;
        send(body);
    }

    JsonNode? Dispatch(string type, JsonObject msg)
    {
        switch (type)
        {
            case "init":
                StartLogScan();
                StartHashes();
                return new JsonObject
                {
                    ["settings"] = ToNode(Settings),
                    ["store"] = ToNode(store),
                    ["defaults"] = new JsonObject { ["settings"] = ToNode(new Settings()), ["store"] = ToNode(ProfileStore.Default()) },
                    ["exists"] = Exists(),
                    ["menu"] = MenuState(),
                    ["builds"] = Builds(),
                    ["git"] = Git(),
                    ["warming"] = warm is { HasExited: false },
                };
            case "saveSettings":
            {
                var s = msg["settings"].Deserialize<Settings>(Json) ?? throw new Exception("no settings");
                var themeChanged = s.Theme != Settings.Theme;
                Settings = s;
                Save(Paths.SettingsFile, s);
                if (themeChanged) applyTheme(s.Theme);
                return new JsonObject { ["menu"] = MenuState(), ["builds"] = Builds(), ["git"] = Git(), ["exists"] = Exists() };
            }
            case "saveProfiles":
                store = msg["store"].Deserialize<ProfileStore>(Json) ?? throw new Exception("no profiles");
                Save(Paths.ProfilesFile, store);
                return null;
            case "preview":
                return new JsonObject { ["script"] = BuildScript(ProfileFrom(msg)) };
            case "launch":
                return Launch(ProfileFrom(msg));
            case "fixMenu":
                return FixMenu();
            case "menu":
                return MenuState();
            case "builds":
                StartHashes();
                return new JsonObject { ["builds"] = Builds(), ["git"] = Git() };
            case "refreshLogs":
                StartLogScan();
                return null;
            case "warmStart":
                StartWarm();
                return null;
            case "warmStop":
                try { if (warm is { HasExited: false }) warm.Kill(true); } catch { }
                return null;
            case "setAside":
                return SetAside();
            case "open":
                Open((string?)msg["path"] ?? throw new Exception("no path"));
                return null;
            case "openLogsFolder":
                Open(Settings.LogsDir);
                return null;
            case "openCacheFolder":
                Open(Settings.CacheDir);
                return null;
            default:
                throw new Exception("unknown message " + type);
        }
    }

    JsonObject Exists() => new()
    {
        ["game"] = File.Exists(Settings.GameExe),
        ["victory"] = File.Exists(Settings.VictoryExe),
        ["script"] = File.Exists(Settings.PlayScript),
    };

    static Profile ProfileFrom(JsonObject msg) =>
        msg["profile"].Deserialize<Profile>(Json) ?? throw new Exception("no profile");

    static void Open(string path)
    {
        if (!File.Exists(path) && !Directory.Exists(path)) throw new Exception("not found: " + path);
        Process.Start(new ProcessStartInfo(path) { UseShellExecute = true });
    }

    // ---- launching ------------------------------------------------------------------------------------------

    static string Quote(string s) => "'" + s.Replace("'", "''") + "'";

    [GeneratedRegex(@"^[A-Za-z_][A-Za-z0-9_]*$")]
    private static partial Regex KeyPattern();

    public string BuildScript(Profile p)
    {
        var sb = new StringBuilder();
        sb.Append("& ").Append(Quote(Settings.PlayScript))
          .Append(" -Exe ").Append(Quote(Settings.GameExe))
          .Append(" -Victory ").Append(Quote(Settings.VictoryExe));
        sb.Append(p.Preset == "series-x-1080" ? " -Res 1080" : " -SeriesS");
        sb.Append(" -NoFrameGenReady");
        if (p.Dlss != "quality" && DlssModes.Contains(p.Dlss)) sb.Append(" -Dlss ").Append(p.Dlss);
        var on = p.Switches.Where(s => s.On && KeyPattern().IsMatch(s.Key.Trim())).ToList();
        if (on.Count > 0)
        {
            sb.Append(" -More @{");
            sb.Append(string.Join("; ", on.Select(s => s.Key.Trim() + "=" + Quote(s.Value.Trim()))));
            sb.Append('}');
        }
        sb.Append("\r\n");
        return sb.ToString();
    }

    JsonObject Launch(Profile p)
    {
        if (!File.Exists(Settings.PlayScript)) throw new Exception("play script not found: " + Settings.PlayScript);
        if (!File.Exists(Settings.GameExe)) throw new Exception("game executable not found: " + Settings.GameExe);
        if (!File.Exists(Settings.VictoryExe)) throw new Exception("victory.exe not found: " + Settings.VictoryExe);
        if (warm is { HasExited: false }) throw new Exception("warming is running; stop it first");
        var script = BuildScript(p);
        File.WriteAllText(Paths.LaunchScript, script, new UTF8Encoding(true));
        var repo = Path.GetDirectoryName(Path.GetDirectoryName(Settings.PlayScript)) ?? Paths.Home;
        var psi = new ProcessStartInfo("powershell.exe")
        {
            UseShellExecute = true,
            WorkingDirectory = repo,
        };
        foreach (var a in new[] { "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", Paths.LaunchScript })
            psi.ArgumentList.Add(a);
        using var proc = Process.Start(psi) ?? throw new Exception("powershell did not start");
        return new JsonObject { ["pid"] = proc.Id, ["script"] = script, ["path"] = Paths.LaunchScript };
    }

    // ---- the F1 menu's saved settings -----------------------------------------------------------------------

    [GeneratedRegex(@"^\s*(VICTORY_[A-Z0-9_]+)\s*=(.*)$")]
    private static partial Regex MenuLine();

    JsonObject MenuState()
    {
        var path = Settings.MenuSettings;
        var o = new JsonObject { ["path"] = path, ["exists"] = File.Exists(path) };
        if (!File.Exists(path)) return o;
        var values = new JsonObject();
        foreach (var line in File.ReadAllLines(path))
        {
            var m = MenuLine().Match(line);
            if (m.Success) values[m.Groups[1].Value] = m.Groups[2].Value.Trim();
        }
        var dlss = (string?)values["VICTORY_MENU_DLSS"];
        var fg = (string?)values["VICTORY_MENU_FRAMEGEN"];
        var problems = new JsonArray();
        if (dlss == "off") problems.Add("VICTORY_MENU_DLSS=off");
        if (!string.IsNullOrEmpty(fg) && fg != "0") problems.Add("VICTORY_MENU_FRAMEGEN=" + fg);
        o["values"] = values;
        o["problems"] = problems;
        return o;
    }

    JsonObject FixMenu()
    {
        var path = Settings.MenuSettings;
        if (!File.Exists(path)) throw new Exception("not found: " + path);
        Directory.CreateDirectory(Paths.Backups);
        var backup = Path.Combine(Paths.Backups,
            Path.GetFileName(path) + "." + DateTime.Now.ToString("yyyyMMdd-HHmmss", CultureInfo.InvariantCulture) + ".bak");
        File.Copy(path, backup, false);
        var text = File.ReadAllText(path);
        var nl = text.Contains("\r\n") ? "\r\n" : "\n";
        var lines = text.Split('\n').Select(l => l.TrimEnd('\r')).ToList();
        if (lines.Count > 0 && lines[^1].Length == 0) lines.RemoveAt(lines.Count - 1);
        void Set(string key, string value)
        {
            var found = false;
            for (var i = 0; i < lines.Count; i++)
            {
                var m = MenuLine().Match(lines[i]);
                if (m.Success && m.Groups[1].Value == key) { lines[i] = key + "=" + value; found = true; }
            }
            if (!found) lines.Add(key + "=" + value);
        }
        Set("VICTORY_MENU_DLSS", "quality");
        Set("VICTORY_MENU_FRAMEGEN", "0");
        File.WriteAllText(path, string.Join(nl, lines) + nl, new UTF8Encoding(false));
        var state = MenuState();
        state["backup"] = backup;
        return state;
    }

    // ---- builds ---------------------------------------------------------------------------------------------

    JsonArray Builds()
    {
        var list = new JsonArray();
        var dir = Path.GetDirectoryName(Settings.VictoryExe);
        if (dir is null || !Directory.Exists(dir)) return list;
        foreach (var f in new DirectoryInfo(dir).GetFiles("*.exe").OrderByDescending(f => f.LastWriteTime))
        {
            list.Add(new JsonObject
            {
                ["name"] = f.Name,
                ["path"] = f.FullName,
                ["size"] = f.Length,
                ["modified"] = f.LastWriteTime.ToString("o", CultureInfo.InvariantCulture),
                ["launch"] = string.Equals(f.FullName, Path.GetFullPath(Settings.VictoryExe), StringComparison.OrdinalIgnoreCase),
            });
        }
        return list;
    }

    readonly Dictionary<string, (DateTime Time, string Hash)> hashCache = new();

    void StartHashes()
    {
        var dir = Path.GetDirectoryName(Settings.VictoryExe);
        if (dir is null || !Directory.Exists(dir)) return;
        Task.Run(() =>
        {
            foreach (var f in new DirectoryInfo(dir).GetFiles("*.exe"))
            {
                try
                {
                    string hash;
                    lock (hashCache)
                    {
                        if (hashCache.TryGetValue(f.FullName, out var c) && c.Time == f.LastWriteTimeUtc) hash = c.Hash;
                        else hash = "";
                    }
                    if (hash.Length == 0)
                    {
                        using var s = new FileStream(f.FullName, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete);
                        hash = Convert.ToHexString(SHA256.HashData(s)).ToLowerInvariant();
                        lock (hashCache) hashCache[f.FullName] = (f.LastWriteTimeUtc, hash);
                    }
                    Event("buildHash", new JsonObject { ["path"] = f.FullName, ["sha256"] = hash });
                }
                catch { }
            }
        });
    }

    JsonObject Git()
    {
        var o = new JsonObject { ["worktree"] = Settings.Worktree };
        string? Run(params string[] args)
        {
            try
            {
                var psi = new ProcessStartInfo("git") { UseShellExecute = false, RedirectStandardOutput = true, RedirectStandardError = true, CreateNoWindow = true };
                psi.ArgumentList.Add("-C");
                psi.ArgumentList.Add(Settings.Worktree);
                foreach (var a in args) psi.ArgumentList.Add(a);
                using var p = Process.Start(psi)!;
                var output = p.StandardOutput.ReadToEnd();
                p.WaitForExit(5000);
                return p.ExitCode == 0 ? output.Trim() : null;
            }
            catch { return null; }
        }
        o["branch"] = Run("rev-parse", "--abbrev-ref", "HEAD");
        var log = Run("log", "-1", "--format=%h%x1f%H%x1f%s%x1f%cI");
        if (log is not null)
        {
            var parts = log.Split('\x1f');
            if (parts.Length == 4)
            {
                o["short"] = parts[0];
                o["hash"] = parts[1];
                o["subject"] = parts[2];
                o["date"] = parts[3];
            }
        }
        var dirty = Run("status", "--porcelain", "--untracked-files=no");
        o["dirty"] = dirty is { Length: > 0 };
        return o;
    }

    // ---- tools ----------------------------------------------------------------------------------------------

    [GeneratedRegex(@"\x1b\[[0-9;?]*[A-Za-z]")]
    private static partial Regex Ansi();

    [GeneratedRegex(@"(\d+) of (\d+)(?: in the library)?, (\d+) s")]
    private static partial Regex WarmProgress();

    void StartWarm()
    {
        lock (gate)
        {
            if (warm is { HasExited: false }) throw new Exception("already warming");
            if (!File.Exists(Settings.VictoryExe)) throw new Exception("victory.exe not found: " + Settings.VictoryExe);
            var repo = Path.GetDirectoryName(Path.GetDirectoryName(Settings.PlayScript));
            var psi = new ProcessStartInfo(Settings.VictoryExe)
            {
                UseShellExecute = false,
                RedirectStandardOutput = true,
                RedirectStandardError = true,
                CreateNoWindow = true,
                WorkingDirectory = repo is not null && Directory.Exists(repo) ? repo : Path.GetDirectoryName(Settings.VictoryExe)!,
            };
            psi.ArgumentList.Add("warm");
            var p = new Process { StartInfo = psi, EnableRaisingEvents = true };
            void Line(string? text)
            {
                if (text is null) return;
                text = Ansi().Replace(text, "");
                var o = new JsonObject { ["text"] = text };
                var m = WarmProgress().Match(text);
                if (m.Success)
                {
                    o["done"] = long.Parse(m.Groups[1].Value, CultureInfo.InvariantCulture);
                    o["total"] = long.Parse(m.Groups[2].Value, CultureInfo.InvariantCulture);
                    o["secs"] = long.Parse(m.Groups[3].Value, CultureInfo.InvariantCulture);
                }
                Event("warmLine", o);
            }
            p.OutputDataReceived += (_, e) => Line(e.Data);
            p.ErrorDataReceived += (_, e) => Line(e.Data);
            p.Exited += (_, _) =>
            {
                int code;
                try { code = p.ExitCode; } catch { code = -1; }
                Event("warmExit", new JsonObject { ["code"] = code });
            };
            p.Start();
            p.BeginOutputReadLine();
            p.BeginErrorReadLine();
            warm = p;
            Event("warmStarted", new JsonObject { ["pid"] = p.Id });
        }
    }

    JsonObject SetAside()
    {
        var dir = Settings.CacheDir;
        if (!Directory.Exists(dir)) throw new Exception("not found: " + dir);
        if (Process.GetProcessesByName("victory").Length > 0)
            throw new Exception("victory.exe is running; close the game (or stop warming) first");
        var present = CacheFiles.Where(f => File.Exists(Path.Combine(dir, f))).ToList();
        if (present.Count == 0) throw new Exception("nothing to set aside: none of " + string.Join(", ", CacheFiles) + " is there");
        var target = Path.Combine(dir, "set-aside-" + DateTime.Now.ToString("yyyyMMdd-HHmmss", CultureInfo.InvariantCulture));
        Directory.CreateDirectory(target);
        var moved = new JsonArray();
        foreach (var f in present)
        {
            File.Move(Path.Combine(dir, f), Path.Combine(target, f));
            moved.Add(f);
        }
        return new JsonObject { ["folder"] = target, ["moved"] = moved };
    }

    // ---- logs -----------------------------------------------------------------------------------------------

    [GeneratedRegex(@"(\d\d):(\d\d):(\d\d)(?:\.\d+)?Z?\s.*?([\d.]+) fps, ([\d.]+) ms/frame \(([\d.]+) preparing[^)]*\), (\d+) draws/frame")]
    private static partial Regex FrameLine();

    [GeneratedRegex(@"foxhound-(\d{8})-(\d{6})")]
    private static partial Regex LogName();

    void StartLogScan()
    {
        var scan = Interlocked.Increment(ref logScan);
        var dir = Settings.LogsDir;
        Task.Run(() =>
        {
            var files = Directory.Exists(dir)
                ? new DirectoryInfo(dir).GetFiles("foxhound-*.log").OrderByDescending(f => f.LastWriteTime).Take(40).ToList()
                : new List<FileInfo>();
            var list = new JsonArray();
            foreach (var f in files)
                list.Add(new JsonObject { ["path"] = f.FullName, ["name"] = f.Name, ["size"] = f.Length, ["started"] = Started(f) });
            Event("logs", new JsonObject { ["dir"] = dir, ["items"] = list });
            foreach (var f in files)
            {
                if (scan != Volatile.Read(ref logScan)) return;
                try { Event("logInfo", ParseLog(f)); }
                catch (Exception e) { Event("logInfo", new JsonObject { ["path"] = f.FullName, ["error"] = e.Message }); }
            }
        });
    }

    static string Started(FileInfo f)
    {
        var m = LogName().Match(f.Name);
        if (m.Success && DateTime.TryParseExact(m.Groups[1].Value + m.Groups[2].Value, "yyyyMMddHHmmss",
                CultureInfo.InvariantCulture, DateTimeStyles.None, out var t))
            return t.ToString("o", CultureInfo.InvariantCulture);
        return f.CreationTime.ToString("o", CultureInfo.InvariantCulture);
    }

    static double? Median(List<double> v)
    {
        if (v.Count == 0) return null;
        var s = v.OrderBy(x => x).ToList();
        return s.Count % 2 == 1 ? s[s.Count / 2] : (s[s.Count / 2 - 1] + s[s.Count / 2]) / 2;
    }

    JsonObject ParseLog(FileInfo f)
    {
        lock (logCache)
        {
            if (logCache.TryGetValue(f.FullName, out var c) && c.Size == f.Length && c.Time == f.LastWriteTimeUtc)
                return (JsonObject)c.Info.DeepClone();
        }
        var all = new List<double>();
        var busy = new List<double>();
        var busyMs = new List<double>();
        string? first = null, crash = null;
        int? t0 = null, tLast = null;
        var wrap = 0;
        using (var s = new FileStream(f.FullName, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
        using (var r = new StreamReader(s, Encoding.UTF8, true, 1 << 16))
        {
            string? line;
            while ((line = r.ReadLine()) is not null)
            {
                if (first is null) { first = line; continue; }
                if (crash is null && line.Contains("unhandled exception", StringComparison.OrdinalIgnoreCase))
                {
                    var clean = Ansi().Replace(line, "").Trim();
                    crash = clean.Length > 220 ? clean[..220] + "..." : clean;
                }
                if (!line.Contains(" fps, ", StringComparison.Ordinal)) continue;
                var m = FrameLine().Match(Ansi().Replace(line, ""));
                if (!m.Success) continue;
                var secs = int.Parse(m.Groups[1].Value) * 3600 + int.Parse(m.Groups[2].Value) * 60 + int.Parse(m.Groups[3].Value);
                if (tLast is int prev && secs + wrap < prev) wrap += 86400;
                secs += wrap;
                t0 ??= secs;
                tLast = secs;
                var fps = double.Parse(m.Groups[4].Value, CultureInfo.InvariantCulture);
                var ms = double.Parse(m.Groups[5].Value, CultureInfo.InvariantCulture);
                var draws = long.Parse(m.Groups[7].Value, CultureInfo.InvariantCulture);
                all.Add(fps);
                if (draws >= 3000) { busy.Add(fps); busyMs.Add(ms); }
            }
        }
        first ??= "";
        string? Field(string pattern)
        {
            var m = Regex.Match(first, pattern);
            return m.Success ? m.Groups[1].Value : null;
        }
        var console = Field(@"console=(\S+)") ?? "";
        var switchText = Field(@"switches:\s*(.*)$") ?? "";
        var switches = new JsonArray();
        foreach (var part in switchText.Split(' ', StringSplitOptions.RemoveEmptyEntries))
            if (part.StartsWith("VICTORY_", StringComparison.Ordinal)) switches.Add(part);
        var info = new JsonObject
        {
            ["path"] = f.FullName,
            ["name"] = f.Name,
            ["size"] = f.Length,
            ["started"] = Started(f),
            ["console"] = console,
            ["build"] = Field(@"build=(\S+)"),
            ["exe"] = Field(@"exe=(.*?)\s+switches:"),
            ["dlss"] = first.Contains("VICTORY_DLSS=1", StringComparison.Ordinal),
            ["dlssMode"] = Field(@"VICTORY_DLSS_MODE=(\S+)"),
            ["switches"] = switches,
            ["crash"] = crash is not null,
            ["crashLine"] = crash,
            ["frames"] = all.Count,
            ["busyFrames"] = busy.Count,
            ["busyMedian"] = Median(busy),
            ["busyMin"] = busy.Count > 0 ? busy.Min() : null,
            ["busyMax"] = busy.Count > 0 ? busy.Max() : null,
            ["busyMs"] = Median(busyMs),
            ["median"] = Median(all),
            ["duration"] = t0 is int a && tLast is int b ? b - a : null,
        };
        lock (logCache) logCache[f.FullName] = (f.Length, f.LastWriteTimeUtc, (JsonObject)info.DeepClone());
        return info;
    }
}
