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
                var rb = new RadioButton { Content = content, GroupName = "newdisk", Margin = new Thickness(0, 0, 0, 4) };
                AutomationProperties.SetAutomationId(rb, id);
                rb.Checked += (_, _) => SelectedIndex = i;
                _items.Add(rb); Children.Add(rb);
            }
        }
    }

    /// <summary>One of the three menus under the model; a value with no other is plain text, with no Tab stop.</summary>
    sealed class Menu : StackPanel
    {
        readonly ComboBox _box;
        readonly StackPanel _only;
        readonly TextBlock _value = new() { TextWrapping = TextWrapping.Wrap };
        readonly string _name;
        string _filled = "";
        bool _filling;
        public event Action<int>? Picked;
        public Menu(string name, string id)
        {
            _name = name;
            _box = new ComboBox { Header = name, HorizontalAlignment = HorizontalAlignment.Stretch };
            var header = new TextBlock { Text = name };
            AutomationProperties.SetAccessibilityView(header, Microsoft.UI.Xaml.Automation.Peers.AccessibilityView.Raw);
            _only = new StackPanel { Children = { header, _value } };
            AutomationProperties.SetAutomationId(_box, id);
            AutomationProperties.SetAutomationId(_value, id + ".value");
            _box.SelectionChanged += (_, _) => { if (!_filling && _box.SelectedIndex >= 0) Picked?.Invoke(_box.SelectedIndex); };
            Children.Add(_box); Children.Add(_only);
        }
        /// <summary>The list is refilled only when it differs, so the menu just used keeps focus.</summary>
        public void Fill(IReadOnlyList<(string Label, string? Problem)> items, int at)
        {
            _filling = true;
            var filled = string.Join("\n", items);
            if (filled != _filled)
            {
                _filled = filled;
                _box.Items.Clear();
                foreach (var (label, problem) in items)
                {
                    var text = problem is null ? label : $"{label}: {problem}";
                    var item = new ComboBoxItem { Content = new TextBlock { Text = text, TextWrapping = TextWrapping.Wrap }, IsEnabled = problem is null };
                    AutomationProperties.SetName(item, text);
                    _box.Items.Add(item);
                }
            }
            _box.SelectedIndex = at;
            _filling = false;
            var one = items.Count == 1;
            _box.Visibility = one ? Visibility.Collapsed : Visibility.Visible;
            _only.Visibility = one ? Visibility.Visible : Visibility.Collapsed;
            _value.Text = one ? items[0].Label : "";
            AutomationProperties.SetName(_value, $"{_name}, {_value.Text}");
        }
    }

    static void Say(FrameworkElement on, string text) =>
        (Microsoft.UI.Xaml.Automation.Peers.FrameworkElementAutomationPeer.FromElement(on)
            ?? Microsoft.UI.Xaml.Automation.Peers.FrameworkElementAutomationPeer.CreatePeerForElement(on))?.RaiseNotificationEvent(
            Microsoft.UI.Xaml.Automation.Peers.AutomationNotificationKind.ActionCompleted,
            Microsoft.UI.Xaml.Automation.Peers.AutomationNotificationProcessing.ImportantAll, text, "new.choices");

    /// <summary>An Expander names its header button only when it is first drawn, so name that button too.</summary>
    static void NameLine(Expander line, string name)
    {
        AutomationProperties.SetName(line, name);
        var open = new Queue<DependencyObject>(new[] { (DependencyObject)line });
        while (open.TryDequeue(out var at))
        {
            if (at is FrameworkElement { Name: "ExpanderHeader" } header) { AutomationProperties.SetName(header, name); return; }
            for (var i = 0; i < Microsoft.UI.Xaml.Media.VisualTreeHelper.GetChildrenCount(at); i++) open.Enqueue(Microsoft.UI.Xaml.Media.VisualTreeHelper.GetChild(at, i));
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

        // The chosen configuration and what its model's menus hold.
        ModelChoice? picked = null;
        IReadOnlyList<string> readyMachines = Array.Empty<string>();
        var processor = new Menu(Labels.NewMachine.Processor, "new.processor");
        var cpus = new Menu(Labels.NewMachine.Cpus, "new.cpus");
        var engine = new Menu(Labels.NewMachine.Engine, "new.engine");
        var choicesLine = new Expander { Visibility = Visibility.Collapsed, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch,
            Content = new StackPanel { Spacing = 8, Children = { processor, cpus, engine } } };
        AutomationProperties.SetAutomationId(choicesLine, "new.choices");
        choicesLine.Loaded += (_, _) => { if (picked is not null) NameLine(choicesLine, picked.Spoken); };
        var configuration = new ComboBox { Header = Labels.NewMachine.Model, HorizontalAlignment = HorizontalAlignment.Stretch };
        AutomationProperties.SetAutomationId(configuration, "new.configuration");
        var switching = false;
        var sayNoDisk = false;
        var choose = Heading(Ui.T(OrigamiUiString.ChooseAMachine));
        var modelTitle = new TextBlock { Text = Ui.T(OrigamiUiString.SearchMachineCatalogue), TextWrapping = TextWrapping.Wrap, VerticalAlignment = VerticalAlignment.Center };
        var disclosure = new FontIcon { Glyph = "\uE76C", FontSize = 12, VerticalAlignment = VerticalAlignment.Center };
        var modelRow = new Grid { ColumnSpacing = 8, Children = { modelTitle, disclosure } };
        modelRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        modelRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        Grid.SetColumn(disclosure, 1);
        var all = new Button { Content = modelRow, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch };
        AutomationProperties.SetName(all, modelTitle.Text);
        AutomationProperties.SetAccessibilityView(disclosure, Microsoft.UI.Xaml.Automation.Peers.AccessibilityView.Raw);
        var screenNote = Caption("new.screen-note");
        var back = new Button { Content = Ui.T(OrigamiUiString.BackToMachineChoices) };
        var search = new AutoSuggestBox { Header = Labels.NewMachine.Model, PlaceholderText = Ui.T(OrigamiUiString.SearchMachineCatalogue) };
        var results = new StackPanel { Spacing = 4 };
        var catalogueHeading = Heading(Ui.T(OrigamiUiString.AllMachines));
        var catalogue = new StackPanel { Spacing = 8, Children = { back, catalogueHeading, search, results }, Visibility = Visibility.Collapsed };
        var retry = new Button { Content = Ui.T(OrigamiUiString.RetryMachineCatalogue), Visibility = Visibility.Collapsed };
        AutomationProperties.SetAutomationId(choose, "new.choose");
        AutomationProperties.SetAutomationId(all, "new.all");
        AutomationProperties.SetAutomationId(modelTitle, "new.model.title");
        AutomationProperties.SetHelpText(all, Ui.T(OrigamiUiString.SearchMachineCatalogue));
        AutomationProperties.SetAutomationId(catalogueHeading, "new.catalogue.heading");
        AutomationProperties.SetAutomationId(search, "new.search");
        AutomationProperties.SetAutomationId(back, "new.back");
        AutomationProperties.SetAutomationId(retry, "new.retry");
        // Only for a model whose PROM nobody can download.
        string? prom = null;
        var promFile = new TextBox { Header = Ui.T(OrigamiUiString.BootProm), IsReadOnly = true, Width = 290 };
        var promChoose = new Button { Content = Ui.T(OrigamiUiString.ChooseFile), VerticalAlignment = VerticalAlignment.Bottom };
        var promRow = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Visibility = Visibility.Collapsed, Children = { promFile, promChoose } };
        AutomationProperties.SetAutomationId(promFile, "new.prom");
        AutomationProperties.SetAutomationId(promChoose, "new.prom.choose");
        bool NeedsProm() => picked?.Offering.NeedsProm == true;
        void SetProm(string? path) { prom = path; promFile.Text = Path.GetFileName(path) ?? ""; }
        var name = new TextBox { Header = Labels.NewMachine.Name };
        var nameError = Note("new.name.error", "", Ui.ToneBrush(Tone.Critical));

        var labels = core.Labels();
        var disk = new DiskList { Spacing = 2 };
        var diskDetails = new Expander { Visibility = Visibility.Collapsed, Header = Ui.T(OrigamiUiString.ChangeSystemDisk), HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch };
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
            var model = picked?.Offering;
            var runsIrix = model?.RunsIrix ?? true;
            options = OrigamiFfiMethods.OrigamiDiskOptionsForMachine(
                ready.Count > 0 || (runsIrix && (diskFault || loadingDisks)),
                model?.Product ?? "", runsIrix, OrigamiPlatform.Windows).ToList();
            filling = true;
            disk.Fill(options.Select(o =>
            {
                var title = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Children = { new TextBlock { Text = o.Title } } };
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
            if (picked is null || loadingDisks) return;
            var turn = ++asked;
            var offering = picked.Offering.Id;
            var engineId = picked.Offering.Engine;
            var bootProm = prom;
            loadingDisks = true;
            diskFault = false;
            SyncRetry();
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
            if (Chosen() != OrigamiDiskChoice.Ready)
            {
                switching = true;
                diskDetails.IsExpanded = true;
                switching = false;
            }
            var none = !failed && found.Count == 0 && picked!.Offering.RunsIrix;
            Show(diskStatus, failed ? Ui.T(OrigamiUiString.ConnectToRefreshReadyMadeDisks)
                : none ? Ui.T(OrigamiUiString.NoReadyMadeDiskForThisMachine) : null);
            if (none && sayNoDisk) Say(choicesLine, diskStatus.Text);
            sayNoDisk = false;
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
        var advanced = new Expander { Visibility = Visibility.Collapsed, Header = Labels.NewMachine.Advanced, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch,
            Content = new StackPanel { Spacing = 8, Children = { configuration, id, idCaption, idError, address, addressShown, typed, addressError } } };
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
        AutomationProperties.SetAutomationId(name, "new.name");
        AutomationProperties.SetAutomationId(diskDetails, "new.disk.change");
        AutomationProperties.SetAutomationId(advanced, "new.advanced");
        diskDetails.Content = new StackPanel { Spacing = 8, Children = { disk, release, sizeRow, picture.Root } };
        var diskHeading = Heading(Ui.T(OrigamiUiString.Disk));
        diskHeading.Visibility = Visibility.Collapsed;
        AutomationProperties.SetAutomationId(diskHeading, "new.disk.heading");
        var choices = new StackPanel
        {
            Spacing = 10,
            Children = { choose, all, choicesLine, screenNote, promRow, diskHeading,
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
        var checkingName = false;
        string? nameProblem = null;
        int nameCheck = 0;
        var busy = false;
        void SyncRetry() => retry.Visibility = diskFault ? Visibility.Visible : Visibility.Collapsed;
        void Sync() => dlg.IsPrimaryButtonEnabled = !busy && !identityPending && !namePending && !checkingName && nameProblem is null && choices.Visibility == Visibility.Visible
            && NewMachine.CanCreate(name.Text, picked is not null, NeedsProm(), prom) && identityProblem is null
            && Chosen() is { } choice && (choice != OrigamiDiskChoice.Image || picture.Choice.Ready)
            && (choice != OrigamiDiskChoice.Ready || !loadingDisks && SelectedDisk() is { Name.Length: > 0 });
        int round = 0;
        bool writing = false;
        string? TypedAddress() => custom.IsChecked == true && typed.Text.Trim() is { Length: > 0 } a ? a : null;
        async void RefreshIdentity()
        {
            if (picked is null) return;
            var mine = ++round;
            identityPending = true;
            Sync();
            var wanted = id.Text;
            IdentityPreview p;
            try { p = await core.PreviewIdentityAsync(picked.Offering.Id, picked.Offering.Engine, wanted, TypedAddress()); }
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
            sizeRow.Visibility = choice is OrigamiDiskChoice.Install or OrigamiDiskChoice.Empty
                ? Visibility.Visible : Visibility.Collapsed;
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
        void AskProm()
        {
            SetProm(null);
            promRow.Visibility = NeedsProm() ? Visibility.Visible : Visibility.Collapsed;
            Show(screenNote, picked?.Offering.ScreenNote);
            Sync();
        }
        promChoose.Click += async (_, _) =>
        {
            if (await PathPicker.PickFileAsync() is not { } path) return;
            SetProm(path);
            ++asked;
            loadingDisks = false;
            SyncReady();
            Sync();
        };
        name.TextChanged += async (_, _) =>
        {
            var turn = ++nameCheck;
            var wanted = name.Text.Trim();
            nameProblem = null;
            Show(nameError, null);
            checkingName = wanted.Length != 0;
            Sync();
            if (!checkingName) return;
            string? problem;
            try { problem = await core.MachineNameProblemAsync(wanted); }
            catch (Exception ex) { problem = core.ProblemOf(ex).Message; }
            if (turn != nameCheck) return;
            checkingName = false;
            nameProblem = problem;
            Show(nameError, problem);
            if (problem is not null && nameError.XamlRoot is not null) nameError.StartBringIntoView();
            Sync();
        };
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
        void ShowChoices()
        {
            var (chosen, choice) = (picked!.Offering, picked);
            processor.Fill(choice.Processors.Select(p => (p, (string?)null)).ToList(), choice.Processors.ToList().IndexOf(chosen.Processor));
            cpus.Fill(choice.Cpus.Select(c => (c.Cpus.ToString(), c.Problem)).ToList(), choice.Cpus.ToList().FindIndex(c => c.Cpus == chosen.Cpus));
            engine.Fill(choice.Engines.Select(e => (core.EngineName(e), (string?)null)).ToList(), choice.Engines.ToList().IndexOf(chosen.Engine));
            var was = switching;
            switching = true;
            var words = choice.Configurations.Select(o => NewMachine.ConfigurationLabel(o, choice.Configurations, core.EngineName)).ToList();
            // Another model's list only: refilling the one just used would drop focus.
            if (configuration.ItemsSource is not List<string> shown || !shown.SequenceEqual(words)) configuration.ItemsSource = words;
            configuration.SelectedIndex = choice.Configurations.ToList().IndexOf(chosen);
            switching = was;
            choicesLine.Header = choice.Line;
            NameLine(choicesLine, choice.Spoken);
        }
        void Select(ModelChoice next)
        {
            // A ready-made disk fits one configuration. Another choice stays with the model, a dropped image always.
            var keep = image is not null && picked is null ? OrigamiDiskChoice.Image : Chosen();
            var sameModel = picked?.Offering.Product == next.Offering.Product;
            if (keep == OrigamiDiskChoice.Ready || !sameModel && !(image is not null && keep == OrigamiDiskChoice.Image)) keep = null;
            switching = true;
            picked = next;
            var offering = next.Offering;
            ShowChoices();
            // Between Windows and IRIX the disk choice starts afresh, a dropped image too.
            if (picture.SetProduct(offering.Product)) keep = null;
            modelTitle.Text = offering.ProductName;
            AutomationProperties.SetName(all, modelTitle.Text);
            Show(diskStatus, null);
            ++asked;
            readyLoaded = loadingDisks = diskFault = false;
            SetReady(Array.Empty<ReadyDisk>(), null);
            diskHeading.Visibility = diskDetails.Visibility = advanced.Visibility = choicesLine.Visibility = Visibility.Visible;
            diskDetails.IsExpanded = keep is not null;
            FillDisks(keep);
            switching = false;
            AskProm();
            SyncReady();
            SuggestName(offering.Product);
            RefreshIdentity();
            SyncRetry();
        }
        void Change(ModelWanted wanted)
        {
            if (picked is null || core.Choose(picked.Offering.Product, wanted, readyMachines) is not { } next) return;
            if (next.Offering == picked.Offering) return;
            var said = picked.Spoken;
            sayNoDisk = true;
            Select(next);
            if (next.Spoken != said) Say(choicesLine, next.Spoken);
        }
        // With the ID, a node-board layout from the Model menu survives an engine change.
        ModelWanted Now() => NewMachine.Wanted(picked!.Offering);
        processor.Picked += i => Change(Now() with { Processor = picked!.Processors[i] });
        cpus.Picked += i => Change(Now() with { Cpus = picked!.Cpus[i].Cpus });
        engine.Picked += i => Change(Now() with { Engine = picked!.Engines[i] });
        configuration.SelectionChanged += (_, _) =>
        {
            if (!switching && configuration.SelectedIndex >= 0) Change(NewMachine.Wanted(picked!.Configurations[configuration.SelectedIndex]));
        };
        void ShowCatalogue(bool show)
        {
            choices.Visibility = show ? Visibility.Collapsed : Visibility.Visible;
            catalogue.Visibility = show ? Visibility.Visible : Visibility.Collapsed;
            scroll.ChangeView(null, 0, null, true);
            if (show) search.Focus(FocusState.Programmatic);
            Sync();
        }
        void PickModel(Offering model)
        {
            // Picking the chosen model again keeps its choices.
            if (picked?.Offering.Product != model.Product)
            {
                if (core.Choose(model.Product, new ModelWanted(), readyMachines) is not { } next) return;
                sayNoDisk = false;
                choicesLine.IsExpanded = false;
                Select(next);
            }
            ShowCatalogue(false);
            all.Focus(FocusState.Programmatic);
        }
        IEnumerable<Offering> Matches() => NewMachine.Search(offerings, search.Text);
        void ShowMatches()
        {
            results.Children.Clear();
            foreach (var family in Matches().GroupBy(o => o.Family))
            {
                if (family.Key.Length > 0) results.Children.Add(Heading(family.Key));
                foreach (var model in family)
                {
                    var row = new Button { Content = model.ProductName, HorizontalAlignment = HorizontalAlignment.Stretch };
                    AutomationProperties.SetAutomationId(row, "new.model." + model.Product);
                    row.Click += (_, _) => PickModel(model);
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
            if (busy || catalogue.Visibility == Visibility.Visible || FocusManager.GetFocusedElement(host.XamlRootForTest) is TextBox or ComboBox || char.IsControl(e.Character) || char.IsWhiteSpace(e.Character)) return;
            ShowCatalogue(true);
            search.Text = e.Character.ToString();
            e.Handled = true;
        };
        dlg.Opened += (_, _) => all.Focus(FocusState.Programmatic);
        ShowMatches();
        async void LoadReadyMachines()
        {
            // Only breaks a tie between processors, so a disk server that cannot be reached leaves it empty.
            try { readyMachines = await core.ReadyMachinesAsync(); }
            catch (Exception) { }
        }
        LoadReadyMachines();
        retry.Click += (_, _) => SyncReady();
        if (image is not null) await picture.SetAsync(image);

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
                    OrigamiDiskChoice.Install or OrigamiDiskChoice.Empty => new SystemDisk.Empty((uint)size.Value),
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
                created = await core.CreateMachineAsync(name.Text.Trim(), picked!.Offering.Id, picked.Offering.Engine, attempt.Token, system, progress, new IdentityRequest(id.Text, TypedAddress()), prom);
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
        ++nameCheck;
        return created is { } key ? (key, openInstall) : null;
    }

    static async Task Message(MainWindow host, string title, string text) =>
        await host.ShowDialogAsync(new ContentDialog { XamlRoot = host.XamlRootForTest, Title = title, Content = text, CloseButtonText = Ui.T(OrigamiUiString.Done) });
}
