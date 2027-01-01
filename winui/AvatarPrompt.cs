using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private readonly ComboBox models = new()
    {
        PlaceholderText = "Choose an installed model", HorizontalAlignment = HorizontalAlignment.Stretch
    };
    private readonly TextBox prompt = new()
    {
        Header = "Describe a robot", AcceptsReturn = true, MinHeight = 145, MaxHeight = 360,
        TextWrapping = TextWrapping.Wrap, PlaceholderText = "Describe a palette, expression and features…"
    };
    private readonly TextBlock modelStatus = Note("Start trusted local Ollama separately. Choose an installed GGUF model that supports structured output.");
    private readonly TextBlock requestStatus = Note("");
    private readonly TextBlock promptTitle = Heading("Current design");
    private readonly Button suggestButton = new() { Content = "Suggest design", IsEnabled = false };
    private readonly Button checkButton = new() { Content = "Check models" };
    private readonly TextBlock counter = Note("0 / 1,200  ·  Session only");
    private readonly ProgressBar requestProgress = new() { IsIndeterminate = true, Visibility = Visibility.Collapsed };
    private readonly StackPanel featureReview = new() { Spacing = 10 };
    private readonly Grid promptPane = new();
    private readonly DispatcherTimer requestTimer = new() { Interval = TimeSpan.FromMilliseconds(400) };
    private bool pending, hasSuggestion, stopping;
    private long requestedAt;
    private string? previousModel;
    private JsonElement suggestionView;

    private FrameworkElement PromptPage()
    {
        AutomationProperties.SetName(models, "Local chat model");
        AutomationProperties.SetName(requestProgress, "Local request in progress");
        ToolTipService.SetToolTip(suggestButton, "Suggest design (Ctrl+Enter)");
        suggestButton.Style = StyleFor("AccentButtonStyle");
        suggestButton.Click += async (_, _) => await GuardAsync(() => RequestAsync(false));
        checkButton.Click += async (_, _) => await GuardAsync(() => RequestAsync(true));
        requestTimer.Tick += async (_, _) =>
        {
            requestTimer.Stop();
            UpdateActivity();
            await GuardAsync(CheckReplyAsync);
        };
        models.SelectionChanged += (_, _) => UpdatePromptActions();
        prompt.BeforeTextChanging += (_, args) =>
        {
            if (args.NewText.Length <= 1200 || args.NewText.ReplaceLineEndings("\n").EnumerateRunes().Count() <= 1200) return;
            args.Cancel = true;
            counter.Text = "Edit not applied. Use up to 1,200 characters.";
        };
        prompt.TextChanged += (_, _) =>
        {
            int length = prompt.Text.ReplaceLineEndings("\n").EnumerateRunes().Count();
            counter.Text = length >= 1200 ? "At limit · check the ending before sending." :
                $"{length:N0} / 1,200  ·  Session only";
            UpdatePromptActions();
        };
        counter.VerticalAlignment = VerticalAlignment.Center;
        counter.TextAlignment = TextAlignment.Right;
        var source = Card(Stack(Row(Heading("Local Ollama"), new Grid(), checkButton), models, modelStatus));
        promptPane.Children.Add(Stack(source,
            Card(Stack(prompt, Row(suggestButton, counter, new Grid()), requestProgress, requestStatus,
                Note("Suggest design sends the description and feature schema to 127.0.0.1:11434. Disable cloud features. No images or gallery data are sent."))),
            Note("Only built-in robot parts are available. No portraits, named characters, files or model-provided graphics.")));
        promptPane.Children.Add(featureReview);
        UpdatePromptActions();
        var page = Artboard(1, Card(Stack(promptTitle, Canvas(1))), promptPane);
        void FitPrompt() => prompt.Height = Math.Clamp(page.ActualHeight - source.ActualHeight - 245, 145, 360);
        page.SizeChanged += (_, _) => FitPrompt();
        source.SizeChanged += (_, _) => FitPrompt();
        return page;
    }

    private async Task ShowPromptAsync()
    {
        await InitializeAsync();
        if (hasSuggestion) ReviewFeatures(suggestionView);
        await DrawAsync(1, hasSuggestion ? suggestionView : studio.GetProperty("view"));
    }

    private void UpdatePromptActions()
    {
        checkButton.IsEnabled = models.IsEnabled = prompt.IsEnabled = !pending;
        suggestButton.IsEnabled = !pending && models.SelectedIndex >= 0 && !string.IsNullOrWhiteSpace(prompt.Text);
        requestProgress.Visibility = ShowIf(pending);
        requestStatus.Visibility = ShowIf(!pending && requestStatus.Text.Length > 0);
        featureReview.Visibility = ShowIf(hasSuggestion);
        promptPane.Children[0].Visibility = ShowIf(!hasSuggestion);
        promptTitle.Text = hasSuggestion ? "Suggested design" : "Current design";
        UpdateActivity();
    }

    private async Task RequestAsync(bool scan)
    {
        if (pending || hasSuggestion) return;
        await InitializeAsync();
        if (!scan && models.SelectedItem is not ComboBoxItem) { Notify("Choose a verified local model first."); return; }
        pending = true;
        stopping = false;
        requestedAt = Environment.TickCount64;
        if (scan)
        {
            previousModel = (models.SelectedItem as ComboBoxItem)?.Tag?.ToString();
            models.Items.Clear();
            modelStatus.Text = "Checking local model metadata…";
        }
        requestStatus.Text = scan ? "Checking installed models…" : "Choosing features locally…";
        UpdatePromptActions();
        try
        {
            await CallAsync(new { op = scan ? "models" : "suggest", model = (models.SelectedItem as ComboBoxItem)?.Tag,
                prompt = scan ? "" : prompt.Text.ReplaceLineEndings("\n") });
            if (!hostClosing) requestTimer.Start();
        }
        catch
        {
            pending = false;
            requestStatus.Text = "Could not start a local request.";
            if (scan) modelStatus.Text = "Check models to refresh the list.";
            UpdatePromptActions();
            throw;
        }
    }

    private async Task StopRequestAsync()
    {
        if (!pending || stopping) return;
        stopping = true;
        requestStatus.Text = "Stopping…";
        UpdateActivity();
        await CallAsync(new { op = "stop" });
    }

    private async Task CheckReplyAsync()
    {
        try
        {
            var reply = await CallAsync(new { op = "poll" });
            if (reply.GetProperty("pending").GetBoolean())
            {
                if (!hostClosing) requestTimer.Start();
                return;
            }
            pending = false;
            requestStatus.Text = "";
            if (reply.TryGetProperty("models", out var catalog))
            {
                foreach (var item in catalog.EnumerateArray())
                {
                    string name = item.GetProperty("name").ToString();
                    double size = item.GetProperty("size").GetUInt64() / 1048576.0;
                    models.Items.Add(new ComboBoxItem { Content = $"{name}  ·  {size:N0} MiB", Tag = name });
                    if (name == previousModel) models.SelectedIndex = models.Items.Count - 1;
                }
                modelStatus.Text = models.Items.Count == 0
                    ? "No verified local GGUF models found. Install one separately and check again."
                    : $"{models.Items.Count} verified  ·  {reply.GetProperty("skipped")} hidden (cloud or unverified)";
            }
            else
            {
                suggestionView = reply.GetProperty("view");
                hasSuggestion = true;
                ReviewFeatures(suggestionView);
                await DrawAsync(1, suggestionView);
            }
            if (hostIndex != 1) Notify("Local request finished. Open From a prompt to review.");
        }
        catch (Exception error)
        {
            pending = false;
            if (models.Items.Count == 0) modelStatus.Text = "Check models to refresh the list.";
            requestStatus.Text = stopping ? "Stopped. Studio has not changed." : error.Message;
            if (stopping) return;
            throw;
        }
        finally { UpdatePromptActions(); }
    }

    private void ReviewFeatures(JsonElement view)
    {
        var suggested = view.GetProperty("design");
        var current = studio.GetProperty("view").GetProperty("design");
        static Grid Line(string label, string studio, string proposal, bool muted, bool number = false) =>
            RustyUi.Cells((RustyUi.Cell(label, muted: true), 1.18), (RustyUi.Cell(studio, number, true), 1),
                (RustyUi.Cell(proposal, number, muted), 1.1));
        var table = Stack(Line("Layer", "Studio", "Suggested", true));
        table.Spacing = 9;
        int changes = 0;
        foreach (var (key, label) in Layers)
        {
            string before = TitleCase(current.GetProperty("features").GetProperty(key).ToString());
            string after = TitleCase(suggested.GetProperty("features").GetProperty(key).ToString());
            if (before != after) changes++;
            table.Children.Add(Line(label, before, after, before == after));
        }
        table.Children.Add(Line("Seed", current.GetProperty("seed").ToString(), suggested.GetProperty("seed").ToString(),
            current.GetProperty("seed").GetInt32() == suggested.GetProperty("seed").GetInt32(), true));
        var summary = Stack(RustyUi.Toolbar(Heading("Review choices"), RustyUi.Badge($"{changes} / {Layers.Length} layers changed")),
            table, Note("Use in Studio applies the choices and the seed from your request as one undoable edit."));
        summary.Children.Add(RustyUi.Toolbar(ActionButton("Use in Studio", async () =>
        {
            await ChangeAsync(new { op = "accept" });
            hasSuggestion = false;
            suggestionView = default;
            UpdatePromptActions();
            GoTo(0);
        }, true), ActionButton("Dismiss", async () =>
        {
            await CallAsync(new { op = "dismiss" });
            hasSuggestion = false;
            suggestionView = default;
            UpdatePromptActions();
            await ShowPromptAsync();
        })));
        featureReview.Children.Clear();
        featureReview.Children.Add(Card(summary));
    }

    partial void OnPreviewClosed() => requestTimer.Stop();
}
