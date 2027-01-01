using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private readonly List<(Grid Row, TextBlock Message, Button Stop, Button Details)> statusRows = [];
    private Button BackToStudio() => ActionButton("Back to Studio", () => { GoTo(0); return Task.CompletedTask; });

    private Grid WithActivity(FrameworkElement page)
    {
        var message = Note("");
        var stop = ActionButton("Stop · Esc", StopRequestAsync);
        var details = ActionButton("Details", async () =>
        {
            if (hostDialog) return;
            var dialog = new ContentDialog
            {
                XamlRoot = Root.XamlRoot, RequestedTheme = Root.RequestedTheme, Title = "Gallery protected", CloseButtonText = "Close",
                Content = Stack(Note(studio.GetProperty("warning").ToString()),
                    Note("Back up gallery.json in %LOCALAPPDATA%\\Rusty\\AiAvatar.WinUI. Repair it and reopen the app, or move it aside before saving a new gallery."))
            };
            hostDialog = true;
            try { await dialog.ShowAsync(); }
            finally { hostDialog = false; }
        });
        var row = Row(new Grid(), message, RustyUi.Toolbar(stop, details));
        row.Margin = new(0, 0, 0, 8);
        row.Visibility = Visibility.Collapsed;
        statusRows.Add((row, message, stop, details));
        var layout = new Grid();
        layout.RowDefinitions.Add(new() { Height = GridLength.Auto });
        layout.RowDefinitions.Add(new());
        Grid.SetRow(page, 1);
        layout.Children.Add(row);
        layout.Children.Add(page);
        return layout;
    }

    private void UpdateActivity()
    {
        bool problem = studio.ValueKind == JsonValueKind.Object && studio.GetProperty("warning").ValueKind == JsonValueKind.String;
        string activity = pending ? $"{requestStatus.Text}  ·  {(Environment.TickCount64 - requestedAt) / 1000} s" : "";
        foreach (var item in statusRows)
        {
            item.Row.Visibility = ShowIf(pending || exporting || problem);
            item.Stop.Visibility = ShowIf(pending);
            item.Stop.IsEnabled = !stopping;
            item.Details.Visibility = ShowIf(problem);
            item.Message.Text = activity + (exporting ? "  Rendering PNG…" : "") +
                (problem ? "  Saved designs could not be loaded. Your gallery is protected." : "");
        }
    }

    private async Task<bool> ReviewDiscardAsync(string title, string detail, string accept)
    {
        if (hostDialog || hostClosing) return false;
        var dialog = new ContentDialog
        {
            XamlRoot = Root.XamlRoot, RequestedTheme = Root.RequestedTheme, Title = title, Content = detail, PrimaryButtonText = accept,
            SecondaryButtonText = hostIndex != 0 ? "Return to Studio" : "", CloseButtonText = "Cancel",
            DefaultButton = ContentDialogButton.Close
        };
        hostDialog = true;
        ContentDialogResult choice;
        try { choice = await dialog.ShowAsync(); }
        finally { hostDialog = false; }
        if (choice == ContentDialogResult.Secondary) GoTo(0);
        return choice == ContentDialogResult.Primary;
    }

    private async Task ExploreSeedsAsync()
    {
        await InitializeAsync();
        if (hostDialog || hostClosing || edits.CurrentCount == 0) return;
        int initial = studio.GetProperty("view").GetProperty("design").GetProperty("seed").GetInt32();
        var picture = new Image { Source = portraits[0].Source, Height = Math.Clamp(Root.ActualHeight - 425, 112, 280) };
        var label = Note($"Seed {initial}");
        var slider = new Slider
        {
            Minimum = Math.Max(0, initial - 150), Maximum = Math.Min(999999, initial + 150),
            Value = initial, StepFrequency = 1, SmallChange = 1, LargeChange = 10
        };
        AutomationProperties.SetName(slider, "Preview neighboring seeds");
        AutomationProperties.SetName(picture, "Seed preview");
        var prompt = new ContentDialog
        {
            XamlRoot = Root.XamlRoot, RequestedTheme = Root.RequestedTheme,
            Title = "Explore nearby seeds", PrimaryButtonText = "Use this seed",
            IsPrimaryButtonEnabled = false, CloseButtonText = "Cancel", DefaultButton = ContentDialogButton.Close,
            Content = Scroll(Stack(picture, label, slider, Note("Drag or use arrow keys. Only the chosen seed goes into your undo history.")))
        };
        var delay = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(95) };
        int chosen = initial;
        bool closed = false;
        slider.ValueChanged += (_, _) =>
        {
            delay.Stop();
            label.Text = $"Seed {slider.Value:0}  ·  Drawing…";
            prompt.IsPrimaryButtonEnabled = false;
            delay.Start();
        };
        delay.Tick += async (_, _) =>
        {
            delay.Stop();
            int value = (int)slider.Value;
            try
            {
                var preview = await CallAsync(new { op = "trySeed", seed = value });
                var image = await DecodeAvatarAsync(preview);
                if (closed || value != slider.Value) return;
                picture.Source = image;
                chosen = value;
                label.Text = preview.GetProperty("description").ToString();
                prompt.IsPrimaryButtonEnabled = chosen != initial;
            }
            catch (Exception error)
            {
                if (!closed && value == slider.Value) label.Text = error.Message;
            }
        };
        hostDialog = true;
        ContentDialogResult decision;
        try { decision = await prompt.ShowAsync(); }
        finally
        {
            closed = true;
            delay.Stop();
            hostDialog = false;
        }
        if (decision == ContentDialogResult.Primary) await ChangeAsync(new { op = "seed", seed = chosen });
    }
}
