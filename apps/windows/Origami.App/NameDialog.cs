using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Origami.Logic;
using uniffi.origami_ffi;

namespace Origami.App;

/// <summary>The Rename and Clone dialog: one name field with the core's words about it and, for a clone, the progress of the copy.</summary>
public static class NameDialog
{
    /// <summary>The machine's key once it is renamed or cloned; null when the person gave up.</summary>
    public static async Task<string?> ShowAsync(MainWindow host, ICoreClient core, string key, bool clone)
    {
        var words = await core.NameDialogAsync(key, clone);
        var name = new TextBox { Header = Ui.T(OrigamiUiString.Name), Text = words.Name };
        var problem = new TextBlock { TextWrapping = TextWrapping.Wrap, Foreground = Ui.ToneBrush(Tone.Critical), Visibility = Visibility.Collapsed };
        var note = new TextBlock { Text = words.Note ?? "", TextWrapping = TextWrapping.Wrap, Opacity = 0.7 };
        var bar = new ProgressBar { Minimum = 0, Maximum = 1, Visibility = Visibility.Collapsed };
        var line = new TextBlock { Visibility = Visibility.Collapsed };
        // The dialog's own buttons wait while the copy runs, so it has a Cancel of its own.
        var stop = new Button { Content = Ui.T(OrigamiUiString.Cancel), Visibility = Visibility.Collapsed };
        AutomationProperties.SetAutomationId(stop, "name.cancel");
        AutomationProperties.SetAutomationId(name, "name.entry");
        AutomationProperties.SetAutomationId(problem, "name.error");
        var dlg = new ContentDialog
        {
            XamlRoot = host.XamlRootForTest,
            Title = words.Title,
            Content = new StackPanel { Spacing = 10, Width = 380, Children = { name, problem, note, bar, line, stop } },
            PrimaryButtonText = words.Confirm,
            CloseButtonText = Ui.T(OrigamiUiString.Cancel),
            DefaultButton = ContentDialogButton.Primary,
        };

        void Show(string? text)
        {
            problem.Text = text ?? "";
            problem.Visibility = text is null ? Visibility.Collapsed : Visibility.Visible;
        }
        void Check()
        {
            var why = core.NameProblem(key, name.Text, clone);
            Show(why);
            dlg.IsPrimaryButtonEnabled = clone ? why is null : core.CanRename(key, name.Text);
        }
        name.TextChanged += (_, _) => Check();
        Check();

        string? made = null, left = null;
        var copy = new CancellationTokenSource();
        stop.Click += (_, _) => copy.Cancel();
        dlg.CloseButtonClick += (_, _) => copy.Cancel();
        dlg.PrimaryButtonClick += async (_, e) =>
        {
            var deferral = e.GetDeferral();
            dlg.IsPrimaryButtonEnabled = false;
            name.IsEnabled = false;
            try
            {
                if (clone)
                {
                    var progress = new Progress<CopyProgress>(p =>
                    {
                        bar.Visibility = line.Visibility = stop.Visibility = Visibility.Visible;
                        bar.Value = p.Fraction;
                        line.Text = p.Text;
                    });
                    (made, left) = await core.CloneAsync(key, name.Text.Trim(), progress, copy.Token);
                }
                else made = await core.RenameAsync(key, name.Text.Trim());
            }
            catch (OperationCanceledException) { }
            catch (Exception ex)
            {
                e.Cancel = true;
                bar.Visibility = line.Visibility = stop.Visibility = Visibility.Collapsed;
                name.IsEnabled = true;
                dlg.IsPrimaryButtonEnabled = true;
                Show(core.ProblemOf(ex).Message);
            }
            finally { deferral.Complete(); }
        };
        await host.ShowDialogAsync(dlg);
        if (made is not null && left is not null)
            await host.ShowDialogAsync(new ContentDialog
            {
                XamlRoot = host.XamlRootForTest,
                Title = name.Text.Trim(),
                Content = new TextBlock { Text = left, TextWrapping = TextWrapping.Wrap },
                CloseButtonText = Ui.T(OrigamiUiString.Ok),
            });
        return made;
    }
}
