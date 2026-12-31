using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private readonly ComboBox models = new()
    {
        Header = "Local chat model", PlaceholderText = "Choose an installed model", HorizontalAlignment = HorizontalAlignment.Stretch
    };
    private readonly TextBox prompt = new()
    {
        Header = "Describe a robot", AcceptsReturn = true, MinHeight = 125, MaxHeight = 210,
        TextWrapping = TextWrapping.Wrap, PlaceholderText = "Describe a palette, expression and features…"
    };
    private readonly TextBlock modelStatus = Note("Start trusted local Ollama separately. Choose an installed GGUF model that supports structured output.");
    private readonly TextBlock requestStatus = Note("1,200 characters maximum. Your description stays out of the gallery.");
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
        promptPane.Children.Add(Stack(
            Card(Stack(Heading("Local Ollama"), checkButton, models, modelStatus)),
            Card(Stack(prompt, counter, Note("Suggest design sends your description and the built-in feature schema to 127.0.0.1:11434. Disable cloud features. No images or gallery data are sent."),
                requestProgress, requestStatus, suggestButton)),
            Note("Only built-in robot parts are available. No portraits, named characters, files or model-provided graphics.")));
        promptPane.Children.Add(featureReview);
        UpdatePromptActions();
        return Columns(Scroll(Card(Stack(promptTitle, Canvas(1)))), Scroll(promptPane));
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
            requestStatus.Text = "Only the seven built-in feature choices are accepted.";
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
        var summary = Stack(Heading("Review choices"),
            Note("Compare your studio layers with the proposed choices. Use in Studio applies them as one undoable edit."),
            Columns(Caption("Layer"), Caption("Studio → Suggestion")));
        foreach (var (key, label) in Layers)
        {
            string before = TitleCase(current.GetProperty("features").GetProperty(key).ToString());
            string after = TitleCase(suggested.GetProperty("features").GetProperty(key).ToString());
            summary.Children.Add(Columns(Caption(label), before == after ? Caption(after + " · unchanged") : Note($"{before} → {after}")));
        }
        summary.Children.Add(Columns(Caption("Seed"), Note($"{current.GetProperty("seed")} → {suggested.GetProperty("seed")}")));
        summary.Children.Add(Note("Only the seven built-in features were suggested. The seed is from when you requested the suggestion."));
        summary.Children.Add(Bar(ActionButton("Use in Studio", async () =>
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
