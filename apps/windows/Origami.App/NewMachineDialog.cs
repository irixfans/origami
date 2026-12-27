using uniffi.origami_ffi;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Windows.System;
using Origami.Logic;

namespace Origami.App;

/// <summary>Choose a machine, disk and identity. A failed create stays on the dialog with the core's reason.</summary>
public static class NewMachineDialog
{
    /// <summary>The disk choices as radio buttons I place myself: a RadioButtons control can draw with nothing selected when its
    /// list is filled before it is on screen, and one choice must always show as chosen.</summary>
    public sealed class DiskList : StackPanel
    {
        readonly List<RadioButton> _items = new();
        public string Group { get; init; } = "newdisk";
        int _at = -1;
        public event Action? SelectionChanged;
        public IReadOnlyList<string> Titles => _items.Select(r => (string)((TextBlock)((StackPanel)((StackPanel)r.Content).Children[0]).Children[0]).Text).ToList();
        public int Count => _items.Count;
        public int SelectedIndex
        {
            get => _at;
            set
            {
                if (value == _at) return;
                _at = value;
                for (var i = 0; i < _items.Count; i++) _items[i].IsChecked = i == value;
                SelectionChanged?.Invoke();
            }
        }
        public void Fill(IEnumerable<(UIElement Content, string Id)> choices)
        {
            _at = -1; _items.Clear(); Children.Clear();
            foreach (var (content, id) in choices)
            {
                var i = _items.Count;
                var rb = new RadioButton { Content = content, GroupName = Group, Margin = new Thickness(0, 0, 0, 4) };
                AutomationProperties.SetAutomationId(rb, id);
                rb.Checked += (_, _) => SelectedIndex = i;
                _items.Add(rb); Children.Add(rb);
            }
        }
    }

    static TextBlock Heading(string t) => new() { Text = t, Style = (Style)Application.Current.Resources["BodyStrongTextBlockStyle"], Margin = new Thickness(0, 8, 0, 0) };

    static TextBlock Caption(string id, string text = "") => Note(id, text, Ui.Secondary);

    static TextBlock Note(string id, string text, Microsoft.UI.Xaml.Media.Brush brush)
    {
        var t = new TextBlock { Text = text, TextWrapping = TextWrapping.Wrap, Foreground = brush, Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"], Visibility = text.Length > 0 ? Visibility.Visible : Visibility.Collapsed };
        AutomationProperties.SetAutomationId(t, id);
        return t;
    }

    static void Show(TextBlock t, string? text) { t.Text = text ?? ""; t.Visibility = string.IsNullOrEmpty(text) ? Visibility.Collapsed : Visibility.Visible; }

    /// <summary>Shows the dialog; returns the new machine's key and whether to open Install IRIX on it, or null when cancelled. <paramref name="image"/> is a disk image dropped on the library, chosen at the start.</summary>
    public static async Task<(string Key, bool Install)?> ShowAsync(MainWindow host, ICoreClient core, string? image = null)
    {
        IReadOnlyList<Offering> offerings;
        try { offerings = await Task.Run(core.Catalogue); }
        catch (Exception e) { await Message(host, "Cannot list the machines", e.Message); return null; }
        if (offerings.Count == 0) { await Message(host, "Cannot list the machines", "No engine offers a machine."); return null; }

        var models = NewMachine.Models(offerings);
        var modelIndex = -1;
        var engine = new ComboBox { Header = Labels.NewMachine.Engine, HorizontalAlignment = HorizontalAlignment.Stretch };
        IReadOnlyList<string> engines = Array.Empty<string>();
        var switching = false;
        IReadOnlyList<MachinePick> picks = Array.Empty<MachinePick>();
        var recommendations = new DiskList { Group = "newpick", Spacing = 2 };
        var choose = Heading(Ui.T(OrigamiUiString.ChooseAMachine));
        var selectedModel = Caption("new.model");
        var all = new Button { Content = Ui.T(OrigamiUiString.AllMachines), HorizontalAlignment = HorizontalAlignment.Stretch };
        var back = new Button { Content = Ui.T(OrigamiUiString.BackToMachineChoices) };
        var search = new AutoSuggestBox { Header = Labels.NewMachine.Model, PlaceholderText = Ui.T(OrigamiUiString.SearchMachineCatalogue) };
        var results = new StackPanel { Spacing = 4 };
        var catalogue = new StackPanel { Spacing = 8, Children = { back, Heading(Ui.T(OrigamiUiString.AllMachines)), search, results }, Visibility = Visibility.Collapsed };
        var retry = new Button { Content = Ui.T(OrigamiUiString.RetryMachineCatalogue), Visibility = Visibility.Collapsed };
        var status = Caption("new.catalogue.status");
        AutomationProperties.SetAutomationId(choose, "new.choose");
        AutomationProperties.SetAutomationId(all, "new.all");
        AutomationProperties.SetAutomationId(search, "new.search");
        AutomationProperties.SetAutomationId(back, "new.back");
        AutomationProperties.SetAutomationId(retry, "new.retry");
        AutomationProperties.SetAutomationId(recommendations, "new.picks");
        // Only for a model whose PROM nobody can download.
        string? prom = null;
        var promFile = new TextBox { Header = Ui.T(OrigamiUiString.BootProm), IsReadOnly = true, Width = 290 };
        var promChoose = new Button { Content = Ui.T(OrigamiUiString.ChooseFile), VerticalAlignment = VerticalAlignment.Bottom };
        var promRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Visibility = Visibility.Collapsed, Children = { promFile, promChoose } };
        AutomationProperties.SetAutomationId(promFile, "new.prom");
        AutomationProperties.SetAutomationId(promChoose, "new.prom.choose");
        bool NeedsProm() => modelIndex >= 0 && engine.SelectedIndex >= 0 && NewMachine.NeedsProm(offerings, models[modelIndex].Id, engines[engine.SelectedIndex]);
        void SetProm(string? path) { prom = path; promFile.Text = Path.GetFileName(path) ?? ""; }
        var name = new TextBox { Header = Labels.NewMachine.Name };
        var nameError = Note("new.name.error", "", Ui.ToneBrush(Tone.Critical));

        var labels = core.Labels();
        var disk = new DiskList { Spacing = 2 };
        var diskDetails = new Expander { Header = Ui.T(OrigamiUiString.ChangeSystemDisk), HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch };
        var diskSummary = Caption("new.disk.summary");
        var diskSpace = Caption("new.disk.space");
        var diskLoginHint = Caption("new.disk.login-hint");
        var diskStatus = Caption("new.disk.status");
        List<OrigamiDiskOption> options = new();
        var release = new ComboBox { Header = labels.Release, HorizontalAlignment = HorizontalAlignment.Stretch, Visibility = Visibility.Collapsed };
        IReadOnlyList<ReadyDisk> ready = Array.Empty<ReadyDisk>();
        var filling = false;
        var readyLoaded = false;
        var loadingDisks = false;
        var diskFault = false;
        var asked = 0;
        OrigamiDiskChoice? Chosen() => disk.SelectedIndex >= 0 && disk.SelectedIndex < options.Count ? options[disk.SelectedIndex].Choice : null;
        ReadyDisk? SelectedDisk() => release.SelectedIndex >= 0 && release.SelectedIndex < ready.Count ? ready[release.SelectedIndex] : null;
        void FillDisks(OrigamiDiskChoice? choice)
        {
            var runsIrix = modelIndex >= 0 && models[modelIndex].RunsIrix;
            options = OrigamiFfiMethods.OrigamiDiskOptions(ready.Count > 0 || (runsIrix && (diskFault || loadingDisks)))
                .Where(o => runsIrix || o.Choice != OrigamiDiskChoice.Install).ToList();
            filling = true;
            disk.Fill(options.Select(o =>
            {
                var title = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Children = { new TextBlock { Text = o.Title } } };
                if (o.Recommended && ready.Count > 0)
                    title.Children.Add(new TextBlock { Text = Ui.T(OrigamiUiString.Recommended), Foreground = Ui.Res("AccentTextFillColorPrimaryBrush"), Style = (Style)Application.Current.Resources["CaptionTextBlockStyle"], VerticalAlignment = VerticalAlignment.Center });
                return ((UIElement)new StackPanel { Children = { title, Caption("", o.Caption) } }, "new.disk." + o.Choice);
            }));
            disk.SelectedIndex = options.FindIndex(o => o.Choice == choice);
            filling = false;
            ShowDiskParts();
        }
        void SetReady(IReadOnlyList<ReadyDisk> found, string? preferred)
        {
            ready = found;
            release.ItemsSource = found.Select(d => d.Label).ToList();
            var selected = preferred is null ? -1 : found.ToList().FindIndex(d => d.Name == preferred);
            release.SelectedIndex = selected >= 0 ? selected : found.Count > 0 ? 0 : -1;
        }
        async void SyncReady(bool selectDefault = true)
        {
            if (modelIndex < 0 || engine.SelectedIndex < 0 || loadingDisks) return;
            var turn = ++asked;
            var offering = models[modelIndex].Id;
            var engineId = engines[engine.SelectedIndex];
            var bootProm = prom;
            loadingDisks = true;
            diskFault = false;
            Show(diskStatus, Ui.T(OrigamiUiString.LookingForReadyMadeDisks));
            FillDisks(Chosen());
            IReadOnlyList<ReadyDisk> found;
            bool failed = false;
            try
            {
                var refresh = await core.ChooserDisksAsync(offering, engineId, bootProm);
                found = refresh.Entries;
                failed = !refresh.Fetched;
            }
            catch (Exception) { found = Array.Empty<ReadyDisk>(); failed = true; }
            if (turn != asked) return;
            var previous = Chosen();
            var preferred = SelectedDisk()?.Name;
            loadingDisks = false;
            diskFault = failed;
            readyLoaded = !failed;
            SetReady(found, preferred);
            FillDisks(previous ?? (selectDefault && SelectedDisk() is not null ? OrigamiDiskChoice.Ready : null));
            Show(diskStatus, failed ? Ui.T(OrigamiUiString.ConnectToRefreshReadyMadeDisks)
                : found.Count == 0 && models[modelIndex].RunsIrix ? Ui.T(OrigamiUiString.NoReadyMadeDiskForThisMachine) : null);
            SyncRetry();
        }
        var size = new NumberBox { Header = Ui.T(OrigamiUiString.DiskSize), Value = labels.DefaultGb, Minimum = 1, Maximum = 2048, Width = 160 };
        var sizeRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Visibility = Visibility.Collapsed,
            Children = { size, new TextBlock { Text = Ui.T(OrigamiUiString.Gb), VerticalAlignment = VerticalAlignment.Bottom, Margin = new Thickness(0, 0, 0, 6) } } };
        var picture = new ImagePanel(core, null);
        picture.Root.Visibility = Visibility.Collapsed;

        // Advanced: the machine ID, prefilled with the next free one, and an Ethernet address to use instead of the one it makes.
        var id = new TextBox { Header = Ui.T(OrigamiUiString.MachineId) };
        var idCaption = Caption("new.id.caption");
        var idError = Note("new.id.error", "", Ui.ToneBrush(Tone.Critical));
        var address = new RadioButtons { Header = Ui.T(OrigamiUiString.EthernetAddress) };
        var fromId = new RadioButton { Content = Ui.T(OrigamiUiString.FromTheMachineId), GroupName = "mac", IsChecked = true };
        var custom = new RadioButton { Content = Ui.T(OrigamiUiString.Custom), GroupName = "mac" };
        address.Items.Add(fromId); address.Items.Add(custom);
        var addressShown = Caption("new.mac");
        var typed = new TextBox { PlaceholderText = "08:00:69:__:__:__", IsEnabled = false };
        var addressError = Note("new.mac.error", "", Ui.ToneBrush(Tone.Critical));
        var advanced = new Expander { Header = Labels.NewMachine.Advanced, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch,
            Content = new StackPanel { Spacing = 8, Children = { engine, id, idCaption, idError, address, addressShown, typed, addressError } } };
        AutomationProperties.SetAutomationId(id, "new.id");
        AutomationProperties.SetAutomationId(custom, "new.mac.custom");
        AutomationProperties.SetAutomationId(typed, "new.mac.entry");

        var bar = new ProgressBar { Minimum = 0, Maximum = 1, Visibility = Visibility.Collapsed };
        var line = new TextBlock { Visibility = Visibility.Collapsed };
        var stop = new Button { Content = Ui.T(OrigamiUiString.Cancel), Visibility = Visibility.Collapsed };
        var copy = new CancellationTokenSource();
        stop.Click += (_, _) => copy.Cancel();
        var diskError = Note("new.disk.error", "", Ui.ToneBrush(Tone.Critical));
        AutomationProperties.SetAutomationId(disk, "new.disk");
        AutomationProperties.SetAutomationId(size, "new.size");
        AutomationProperties.SetAutomationId(sizeRow, "new.size.row");
        AutomationProperties.SetAutomationId(release, "new.release");
        AutomationProperties.SetAutomationId(stop, "new.cancel");
        AutomationProperties.SetAutomationId(engine, "new.engine");
        AutomationProperties.SetAutomationId(name, "new.name");
        AutomationProperties.SetAutomationId(diskDetails, "new.disk.change");
        AutomationProperties.SetAutomationId(advanced, "new.advanced");
        diskDetails.Content = new StackPanel { Spacing = 8, Children = { disk, release, sizeRow, picture.Root } };
        var diskHeading = Heading(Ui.T(OrigamiUiString.Disk));
        AutomationProperties.SetAutomationId(diskHeading, "new.disk.heading");
        var choices = new StackPanel
        {
            Spacing = 10,
            Children = { choose, recommendations, selectedModel, all, status, promRow, diskHeading,
                diskSummary, diskDetails, diskSpace, diskLoginHint, diskStatus, retry, diskError, name, nameError, advanced },
        };
        var form = new ContentControl { Content = choices, HorizontalContentAlignment = HorizontalAlignment.Stretch };
        var stack = new StackPanel { Spacing = 10, Width = 420, Children = { form, catalogue, bar, line, stop } };
        // Everything scrolls inside the dialog, so an error under a field further down is reached, never cut off.
        var scroll = new ScrollViewer { Content = stack, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, Padding = new Thickness(0, 0, 12, 0),
            MaxHeight = Math.Max(320, host.AppWindow.Size.Height / host.XamlRootForTest.RasterizationScale - 220) };
        var dlg = new ContentDialog
        {
            XamlRoot = host.XamlRootForTest,
            Title = Ui.T(OrigamiUiString.NewMachine),
            Content = scroll,
            PrimaryButtonText = Ui.T(OrigamiUiString.Create),
            CloseButtonText = Ui.T(OrigamiUiString.Cancel),
            DefaultButton = ContentDialogButton.Primary,
            IsPrimaryButtonEnabled = false,
        };
        string? identityProblem = null;
        var identityPending = false;
        var namePending = false;
        var busy = false;
        var catalogueFault = false;
        var loadingPicks = false;
        var manualSelection = false;
        void SyncRetry() => retry.Visibility = (catalogueFault || diskFault) ? Visibility.Visible : Visibility.Collapsed;
        void Sync() => dlg.IsPrimaryButtonEnabled = !busy && !identityPending && !namePending && choices.Visibility == Visibility.Visible
            && engine.SelectedIndex >= 0 && NewMachine.CanCreate(name.Text, modelIndex, NeedsProm(), prom) && identityProblem is null
            && Chosen() is { } choice && (choice != OrigamiDiskChoice.Image || picture.Choice.Ready)
            && (choice != OrigamiDiskChoice.Ready || !loadingDisks && SelectedDisk() is { Name.Length: > 0 });
        int round = 0;
        bool writing = false;
        string? TypedAddress() => custom.IsChecked == true && typed.Text.Trim() is { Length: > 0 } a ? a : null;
        async void RefreshIdentity()
        {
            if (modelIndex < 0) return;
            var mine = ++round;
            identityPending = true;
            Sync();
            var wanted = id.Text;
            IdentityPreview p;
            try { p = await core.PreviewIdentityAsync(models[modelIndex].Id, engine.SelectedIndex >= 0 ? engines[engine.SelectedIndex] : null, wanted, TypedAddress()); }
            catch (Exception e) { if (mine == round) { identityPending = false; identityProblem = e.Message; Show(idError, e.Message); Sync(); } return; }
            if (mine != round) return;
            // The next free ID fills an empty field, never one the person has started typing.
            if (wanted.Trim().Length == 0 && id.Text.Trim().Length == 0) { writing = true; id.Text = p.EmuId.ToString(); writing = false; }
            if (!p.FromId) { custom.IsChecked = true; fromId.IsEnabled = false; } else fromId.IsEnabled = true;
            Show(idCaption, OrigamiFfiMethods.OrigamiMachineIdCaption(p.EmuId));
            Show(addressShown, p.Mac);
            identityPending = false;
            identityProblem = p.Problem;
            Show(idError, p.Problem is not null && p.Field != IdentityField.Address ? p.Problem : null);
            Show(addressError, p.Problem is not null && p.Field == IdentityField.Address ? p.Problem : null);
            Sync();
        }
        void ShowDiskParts()
        {
            var choice = Chosen();
            release.Visibility = choice == OrigamiDiskChoice.Ready && ready.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
            sizeRow.Visibility = choice == OrigamiDiskChoice.Install ? Visibility.Visible : Visibility.Collapsed;
            picture.Root.Visibility = choice == OrigamiDiskChoice.Image ? Visibility.Visible : Visibility.Collapsed;
            var title = options.FirstOrDefault(o => o.Choice == choice)?.Title;
            var selected = SelectedDisk();
            Show(diskSummary, choice == OrigamiDiskChoice.Ready && selected is not null
                ? OrigamiFfiMethods.OrigamiTitleAndValue(title!, selected.Label) : title);
            var readyDisk = choice == OrigamiDiskChoice.Ready && !loadingDisks ? selected : null;
            Show(diskSpace, readyDisk?.SpaceRequired);
            Show(diskLoginHint, readyDisk?.LoginHint);
            Show(diskError, null);
            Sync();
        }
        id.TextChanged += (_, _) => { if (!writing) RefreshIdentity(); };
        typed.TextChanged += (_, _) => RefreshIdentity();
        custom.Checked += (_, _) => { typed.IsEnabled = true; RefreshIdentity(); };
        fromId.Checked += (_, _) => { typed.IsEnabled = false; RefreshIdentity(); };
        void AskProm() { SetProm(null); promRow.Visibility = NeedsProm() ? Visibility.Visible : Visibility.Collapsed; Sync(); }
        promChoose.Click += async (_, _) =>
        {
            if (await PathPicker.PickFileAsync() is not { } path) return;
            SetProm(path);
            ++asked;
            loadingDisks = false;
            SyncReady();
            Sync();
        };
        engine.SelectionChanged += (_, _) =>
        {
            if (switching || engine.SelectedIndex < 0) return;
            recommendations.SelectedIndex = -1;
            Show(selectedModel, NewMachine.Label(models[modelIndex]));
            var choice = Chosen();
            var wasReady = choice == OrigamiDiskChoice.Ready;
            ++asked;
            readyLoaded = loadingDisks = diskFault = false;
            SetReady(Array.Empty<ReadyDisk>(), null);
            Show(diskStatus, null);
            FillDisks(wasReady ? null : choice);
            if (wasReady)
            {
                switching = true;
                diskDetails.IsExpanded = true;
                switching = false;
            }
            if (diskDetails.IsExpanded) SyncReady(selectDefault: false);
            AskProm();
            RefreshIdentity();
            SyncRetry();
        };
        name.TextChanged += (_, _) => { Show(nameError, null); Sync(); };
        picture.Changed += Sync;
        disk.SelectionChanged += () => { if (!filling) ShowDiskParts(); };
        release.SelectionChanged += (_, _) => ShowDiskParts();
        diskDetails.Expanding += (_, _) => { if (!switching && !readyLoaded) SyncReady(); };

        string? suggested = null;
        int nameTurn = 0;
        async void SuggestName(string product)
        {
            var turn = ++nameTurn;
            var before = name.Text;
            namePending = before.Length == 0 || before == suggested;
            Sync();
            if (!namePending) return;
            try
            {
                var candidate = await core.SuggestedMachineNameAsync(product.ToLowerInvariant());
                if (turn != nameTurn || name.Text != before) return;
                suggested = candidate;
                name.Text = candidate;
            }
            catch (Exception ex) { if (turn == nameTurn) Show(nameError, core.ProblemOf(ex).Message); }
            finally { if (turn == nameTurn) { namePending = false; Sync(); } }
        }
        void SelectModel(int index, MachinePick? pick = null, bool dropped = false)
        {
            var useImage = dropped || (image is not null && Chosen() == OrigamiDiskChoice.Image);
            switching = true;
            modelIndex = index;
            var offering = models[index];
            engines = NewMachine.EnginesFor(offerings, offering.Id);
            engine.ItemsSource = engines.Select(core.EngineName).ToList();
            engine.SelectedIndex = pick is null ? 0 : engines.ToList().IndexOf(pick.Engine);
            engine.Visibility = engines.Count > 1 ? Visibility.Visible : Visibility.Collapsed;
            Show(selectedModel, pick is null ? NewMachine.Label(offering) : null);
            Show(status, null);
            Show(diskStatus, null);
            ++asked;
            readyLoaded = loadingDisks = diskFault = false;
            SetReady(pick is null ? Array.Empty<ReadyDisk>() : new[] { pick.Disk }, pick?.Disk.Name);
            diskDetails.Visibility = Visibility.Visible;
            diskDetails.IsExpanded = pick is null || useImage;
            FillDisks(useImage ? OrigamiDiskChoice.Image : pick is null ? null : OrigamiDiskChoice.Ready);
            switching = false;
            AskProm();
            SyncReady();
            SuggestName(offering.Product);
            RefreshIdentity();
            SyncRetry();
        }
        void ShowCatalogue(bool show)
        {
            choices.Visibility = show ? Visibility.Collapsed : Visibility.Visible;
            catalogue.Visibility = show ? Visibility.Visible : Visibility.Collapsed;
            scroll.ChangeView(null, 0, null, true);
            if (show) search.Focus(FocusState.Programmatic);
            Sync();
        }
        void PickModel(Offering offering)
        {
            manualSelection = true;
            recommendations.SelectedIndex = -1;
            var preferred = picks.FirstOrDefault(p => p.Offering == offering.Id);
            SelectModel(models.ToList().IndexOf(offering), preferred);
            Show(selectedModel, NewMachine.Label(offering));
            ShowCatalogue(false);
            all.Focus(FocusState.Programmatic);
        }
        IEnumerable<Offering> Matches() => NewMachine.Search(models, search.Text);
        void ShowMatches()
        {
            results.Children.Clear();
            foreach (var family in Matches().GroupBy(o => o.Family))
            {
                if (family.Key.Length > 0) results.Children.Add(Heading(family.Key));
                foreach (var offering in family)
                {
                    var row = new Button { Content = NewMachine.Label(offering), HorizontalAlignment = HorizontalAlignment.Stretch };
                    AutomationProperties.SetAutomationId(row, "new.model." + offering.Id);
                    row.Click += (_, _) => PickModel(offering);
                    results.Children.Add(row);
                }
            }
            if (results.Children.Count > 0) return;
            results.Children.Add(Caption("", OrigamiFfiMethods.OrigamiNoMachineMatches(search.Text)));
            var clear = new Button { Content = Ui.T(OrigamiUiString.ClearSearch) };
            clear.Click += (_, _) => { search.Text = ""; search.Focus(FocusState.Programmatic); };
            results.Children.Add(clear);
        }
        all.Click += (_, _) => ShowCatalogue(true);
        back.Click += (_, _) => { ShowCatalogue(false); all.Focus(FocusState.Programmatic); };
        search.TextChanged += (_, _) => ShowMatches();
        search.QuerySubmitted += (_, _) => { if (Matches().FirstOrDefault() is { } o) PickModel(o); };
        var find = new KeyboardAccelerator { Key = VirtualKey.F, Modifiers = VirtualKeyModifiers.Control };
        find.Invoked += (_, e) => { if (!busy) { ShowCatalogue(true); e.Handled = true; } };
        dlg.KeyboardAccelerators.Add(find);
        stack.CharacterReceived += (_, e) =>
        {
            if (busy || catalogue.Visibility == Visibility.Visible || FocusManager.GetFocusedElement(host.XamlRootForTest) is TextBox || char.IsControl(e.Character)) return;
            ShowCatalogue(true);
            search.Text = e.Character.ToString();
            e.Handled = true;
        };
        dlg.Opened += (_, _) => { if (image is null) all.Focus(FocusState.Programmatic); };
        ShowMatches();
        recommendations.SelectionChanged += () =>
        {
            if (recommendations.SelectedIndex < 0) return;
            var pick = picks[recommendations.SelectedIndex];
            manualSelection = true;
            SelectModel(models.ToList().FindIndex(o => o.Id == pick.Offering), pick);
        };
        async void LoadPicks()
        {
            if (loadingPicks) return;
            loadingPicks = true;
            catalogueFault = false;
            SyncRetry();
            Show(status, Ui.T(OrigamiUiString.LookingForReadyMadeDisks));
            try
            {
                var refresh = await core.NewMachinePicksAsync();
                catalogueFault = !refresh.Fetched;
                picks = refresh.Entries.Where(p => offerings.Any(o => NewMachine.Matches(p, o))).ToList();
                recommendations.Fill(picks.Select((p, i) =>
                {
                    var header = new StackPanel { Spacing = 2, Children = { new TextBlock { Text = p.Title, TextWrapping = TextWrapping.Wrap } } };
                    if (i == 0) header.Children.Add(Caption("", Ui.T(OrigamiUiString.Recommended)));
                    header.Children.Add(Caption("", p.Detail));
                    return ((UIElement)header, "new.pick." + p.Offering);
                }));
                if (!manualSelection && picks.Count > 0) recommendations.SelectedIndex = 0;
                Show(status, catalogueFault ? Ui.T(OrigamiUiString.ConnectToRefreshReadyMadeDisks)
                    : modelIndex < 0 && picks.Count == 0 ? Ui.T(OrigamiUiString.ChooseFromAllMachines) : null);
            }
            catch (Exception)
            {
                catalogueFault = true;
                Show(status, modelIndex < 0 ? Ui.T(OrigamiUiString.ConnectToRefreshReadyMadeDisks) : null);
            }
            finally { loadingPicks = false; SyncRetry(); }
        }
        retry.Click += (_, _) =>
        {
            if (modelIndex >= 0) SyncReady();
            if (image is null) LoadPicks();
        };
        diskDetails.Visibility = Visibility.Collapsed;
        if (image is not null)
        {
            manualSelection = true;
            SelectModel(core.DefaultOffering(models), dropped: true);
            await picture.SetAsync(image);
        }
        else LoadPicks();

        string? created = null;
        var openInstall = false;
        dlg.Closing += (_, e) => e.Cancel = busy;
        dlg.PrimaryButtonClick += async (_, e) =>
        {
            var deferral = e.GetDeferral();
            if (!dlg.IsPrimaryButtonEnabled) { e.Cancel = true; deferral.Complete(); return; }
            busy = true;
            form.IsEnabled = false;
            Sync();
            try
            {
                var choice = Chosen();
                SystemDisk? system = choice switch
                {
                    OrigamiDiskChoice.Install => new SystemDisk.Empty((uint)size.Value),
                    OrigamiDiskChoice.Image => picture.Choice.System,
                    OrigamiDiskChoice.Ready => new SystemDisk.Ready(SelectedDisk()!.Name),
                    _ => null,
                };
                var attempt = copy;
                var progress = new Progress<CopyProgress>(p =>
                {
                    if (!busy || copy != attempt) return;
                    bar.Visibility = line.Visibility = stop.Visibility = Visibility.Visible;
                    bar.Value = p.Fraction;
                    line.Text = p.Text;
                });
                openInstall = choice == OrigamiDiskChoice.Install;
                created = await core.CreateMachineAsync(name.Text.Trim(), models[modelIndex].Id, engines[engine.SelectedIndex], attempt.Token, system, progress, new IdentityRequest(id.Text, TypedAddress()), prom);
            }
            catch (OperationCanceledException)
            {
                // A cancelled download made nothing: stay on the dialog with a fresh token.
                e.Cancel = true;
                copy = new CancellationTokenSource();
                bar.Visibility = line.Visibility = stop.Visibility = Visibility.Collapsed;
            }
            catch (Exception ex)
            {
                e.Cancel = true;
                bar.Visibility = line.Visibility = stop.Visibility = Visibility.Collapsed;
                var problem = core.ProblemOf(ex);
                // The error goes under the field it is about: a disk's under the disk, anything else under the name.
                var under = problem.Fix == ErrorFix.ChooseDisk ? diskError : nameError;
                Show(under, problem.Message);
                under.StartBringIntoView();
            }
            finally
            {
                busy = false;
                form.IsEnabled = true;
                Sync();
                deferral.Complete();
            }
        };
        await host.ShowDialogAsync(dlg);
        return created is { } key ? (key, openInstall) : null;
    }

    static async Task Message(MainWindow host, string title, string text) =>
        await host.ShowDialogAsync(new ContentDialog { XamlRoot = host.XamlRootForTest, Title = title, Content = text, CloseButtonText = Ui.T(OrigamiUiString.Done) });
}
