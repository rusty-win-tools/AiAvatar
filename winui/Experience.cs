using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.Storage.Streams;
using Windows.System;
using Windows.UI;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private static readonly (string Key, string Label)[] Layers =
    [
        ("palette", "Palette"), ("shell", "Shell"), ("crown", "Crown"), ("eyes", "Eyes"),
        ("mouth", "Mouth"), ("badge", "Chest badge"), ("background", "Backdrop")
    ];
    private readonly Image[] portraits = [new(), new(), new()];
    private readonly TextBlock[] descriptions = [Note("Preparing canvas…"), Note(""), Note("")];
    private readonly ComboBox[] sizes = [new(), new(), new()];
    private readonly int[] renderSequence = new int[3];
    private readonly JsonElement[] displayed = new JsonElement[3];
    private readonly Button[] retryPreview = new Button[3];
    private readonly StackPanel layerControls = new() { Spacing = 12 };
    private readonly Dictionary<string, ComboBox> layerPickers = [];
    private readonly RadioButtons palette = new() { Header = "Palette", MaxColumns = 2 };
    private readonly NumberBox seed = new()
    {
        Header = "Seed", Minimum = 0, Maximum = 999999, SmallChange = 1, LargeChange = 100,
        SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline
    };
    private readonly TextBlock canvasTitle = Heading("New design");
    private readonly Button undo = IconButton("\uE7A7", "Undo (Ctrl+Z)");
    private readonly Button redo = IconButton("\uE7A6", "Redo (Ctrl+Y)");
    private readonly ProgressBar renderProgress = new() { IsIndeterminate = true };
    private readonly SemaphoreSlim edits = new(1, 1);
    private Task? startup;
    private JsonElement studio;
    private int side = 512;
    private bool syncing, exporting;

    private void BuildPages()
    {
        CanClosePreviewAsync = async () =>
        {
            if (exporting || edits.CurrentCount == 0)
            {
                Notify("Finish rendering or saving before closing.");
                return false;
            }
            bool changed = studio.ValueKind == JsonValueKind.Object && studio.GetProperty("changed").GetBoolean();
            if (!changed && !pending && !hasSuggestion && prompt.Text.Length == 0) return true;
            return await ReviewDiscardAsync("Close Avatar?", (changed ? "Your studio design has unsaved changes. " : "") +
                "The prompt and unaccepted suggestion will be discarded. Any local request will stop.", "Discard & close");
        };
        undo.Click += async (_, _) => await GuardAsync(() => ChangeAsync(new { op = "undo" }));
        redo.Click += async (_, _) => await GuardAsync(() => ChangeAsync(new { op = "redo" }));
        var studioTools = Bar(undo, redo, ActionButton("Save design…", SaveDesignAsync, true));
        var variations = Bar(ActionButton("Variation", () => ChangeAsync(new { op = "variation" })),
            ActionButton("Randomize", () => ChangeAsync(new { op = "randomize" })));
        var editor = Stack(Card(Stack(variations, Row(new Grid(), seed, ActionButton("Explore…", ExploreSeedsAsync)),
                Note("Drag through poses with Explore, or use Variation for the next seed. Your layers stay the same."))),
            Card(Stack(Heading("Layers"), palette, layerControls)), ActionButton("Choose features from a prompt…", () =>
            {
                GoTo(1);
                return Task.CompletedTask;
            }));
        var canvas = Stack(canvasTitle, Canvas(0), renderProgress,
            Note("Clear backdrop: the checkerboard is only a preview. PNG export preserves transparency."));
        AddPage("Studio", "\uE790", WithActivity(Columns(Scroll(Card(canvas)), Scroll(editor))), InitializeAsync, studioTools);
        AddPage("From a prompt", "\uE945", WithActivity(PromptPage()), ShowPromptAsync, BackToStudio());
        AddPage("Saved designs", "\uE8B9", WithActivity(GalleryPage()), ShowGalleryAsync, BackToStudio());
        AddAccelerator(VirtualKey.S, VirtualKeyModifiers.Control, async () =>
        {
            if (hostIndex == 0) await GuardAsync(SaveDesignAsync);
        });
        AddAccelerator(VirtualKey.R, VirtualKeyModifiers.Control, async () =>
        {
            if (hostIndex == 0) await GuardAsync(() => ChangeAsync(new { op = "randomize" }));
        });
        foreach (var (key, action) in new[] { (VirtualKey.Z, "undo"), (VirtualKey.Y, "redo") })
            AddAccelerator(key, VirtualKeyModifiers.Control, async () =>
            {
                if (hostIndex == 0 && FocusManager.GetFocusedElement(Root.XamlRoot) is not TextBox)
                    await GuardAsync(() => ChangeAsync(new { op = action }));
            });
        AddAccelerator(VirtualKey.E, VirtualKeyModifiers.Control, async () => await GuardAsync(ExportImageAsync));
        AddAccelerator(VirtualKey.F, VirtualKeyModifiers.Control, () => { GoTo(2); filter.Focus(FocusState.Keyboard); });
        AddAccelerator(VirtualKey.Enter, VirtualKeyModifiers.Control, async () =>
        {
            if (hostIndex == 1 && suggestButton.IsEnabled) await GuardAsync(() => RequestAsync(false));
        });
        AddAccelerator(VirtualKey.Escape, VirtualKeyModifiers.None, async () =>
        {
            if (pending) await GuardAsync(StopRequestAsync);
        });
    }

    private static StackPanel Stack(params UIElement[] items)
    {
        var panel = new StackPanel { Spacing = 12 };
        foreach (var item in items) panel.Children.Add(item);
        return panel;
    }

    private static StackPanel Bar(params UIElement[] items)
    {
        var panel = Stack(items);
        panel.Orientation = Orientation.Horizontal;
        panel.Spacing = 8;
        return panel;
    }

    private static ScrollViewer Scroll(UIElement content) => new()
    {
        Content = content, VerticalScrollBarVisibility = ScrollBarVisibility.Auto, Padding = new(0, 0, 10, 8),
        HorizontalScrollMode = ScrollMode.Disabled
    };

    private static Grid Columns(FrameworkElement left, FrameworkElement right)
    {
        var grid = new Grid { ColumnSpacing = 10 };
        grid.ColumnDefinitions.Add(new());
        grid.ColumnDefinitions.Add(new());
        Grid.SetColumn(right, 1);
        grid.Children.Add(left);
        grid.Children.Add(right);
        return grid;
    }

    private static TextBlock Note(string text)
    {
        var note = Caption(text);
        note.TextTrimming = TextTrimming.None;
        note.TextWrapping = TextWrapping.Wrap;
        return note;
    }

    private StackPanel Canvas(int page)
    {
        var image = portraits[page];
        image.MaxHeight = 470;
        image.MaxWidth = 470;
        image.Stretch = Stretch.Uniform;
        AutomationProperties.SetName(image, "Robot preview");
        var size = sizes[page];
        size.MinWidth = 106;
        AutomationProperties.SetName(size, "PNG side length in pixels");
        size.SelectionChanged += (_, _) =>
        {
            if (syncing || size.SelectedIndex < 0) return;
            side = studio.GetProperty("sizes")[size.SelectedIndex].GetInt32();
            foreach (var other in sizes)
                if (other.SelectedIndex != size.SelectedIndex) other.SelectedIndex = size.SelectedIndex;
        };
        retryPreview[page] = ActionButton("Retry preview", async () =>
        {
            if (page == 0) await InitializeAsync();
            if (page == 2) await SelectSavedAsync();
            else await DrawAsync(page, page == 1 && hasSuggestion ? suggestionView : studio.GetProperty("view"));
        });
        retryPreview[page].Visibility = Visibility.Collapsed;
        return Stack(image, descriptions[page], retryPreview[page], Bar(size, ActionButton("Export PNG", ExportImageAsync)));
    }

    private async Task InitializeAsync()
    {
        startup ??= ChangeAsync(new { op = "studio" });
        try { await startup; }
        catch
        {
            startup = null;
            retryPreview[0].Visibility = Visibility.Visible;
            descriptions[0].Text = "Could not open Studio. Check the error and retry.";
            throw;
        }
    }

    private static string TitleCase(string name) => char.ToUpperInvariant(name[0]) + name[1..];

    private void MakeControls()
    {
        var options = studio.GetProperty("choices");
        var swatches = studio.GetProperty("palettes");
        var colors = options.GetProperty("palette").GetProperty("enum");
        for (int i = 0; i < colors.GetArrayLength(); i++)
        {
            var inks = Bar();
            inks.Spacing = 2;
            foreach (var ink in swatches[i].EnumerateArray().Take(3))
            {
                uint rgb = ink.GetUInt32();
                inks.Children.Add(new Border
                {
                    Width = 20, Height = 11, CornerRadius = new(3),
                    Background = new SolidColorBrush(Color.FromArgb(255, (byte)(rgb >> 16), (byte)(rgb >> 8), (byte)rgb))
                });
            }
            var name = TitleCase(colors[i].ToString());
            var option = new RadioButton { Content = Stack(inks, Caption(name)) };
            AutomationProperties.SetName(option, name);
            palette.Items.Add(option);
        }
        palette.SelectionChanged += async (_, _) =>
        {
            if (!syncing && palette.SelectedIndex >= 0)
                await GuardAsync(() => SetLayerAsync("palette", palette.SelectedIndex));
        };
        var controls = new List<ComboBox>();
        foreach (var (key, label) in Layers.Skip(1))
        {
            var choices = options.GetProperty(key).GetProperty("enum");
            var combo = new ComboBox
            {
                Header = label, HorizontalAlignment = HorizontalAlignment.Stretch,
                ItemsSource = choices.EnumerateArray().Select(c => TitleCase(c.ToString())).ToArray()
            };
            combo.SelectionChanged += async (_, _) =>
            {
                if (!syncing && combo.SelectedIndex >= 0) await GuardAsync(() => SetLayerAsync(key, combo.SelectedIndex));
            };
            layerPickers.Add(key, combo);
            controls.Add(combo);
        }
        for (int i = 0; i < controls.Count; i += 2) layerControls.Children.Add(Columns(controls[i], controls[i + 1]));
        seed.ValueChanged += async (_, args) =>
        {
            if (syncing) return;
            if (!double.IsFinite(args.NewValue) || args.NewValue != Math.Floor(args.NewValue))
            {
                SyncEditor();
                Notify("Use a whole-number seed from 0 to 999999.", InfoBarSeverity.Warning);
                return;
            }
            await GuardAsync(() => ChangeAsync(new { op = "seed", seed = (int)args.NewValue }));
        };
        var available = studio.GetProperty("sizes").EnumerateArray().Select(s => s.GetInt32()).ToArray();
        foreach (var item in sizes)
        {
            item.ItemsSource = available.Select(n => $"{n} px").ToArray();
            item.SelectedIndex = Array.IndexOf(available, side);
        }
    }

    private Task SetLayerAsync(string layer, int index)
    {
        string value = studio.GetProperty("choices").GetProperty(layer).GetProperty("enum")[index].ToString();
        return ChangeAsync(new { op = "layer", layer, value });
    }

    private void SyncEditor()
    {
        syncing = true;
        try
        {
            if (layerPickers.Count == 0) MakeControls();
            var design = studio.GetProperty("view").GetProperty("design");
            var features = design.GetProperty("features");
            foreach (var (key, _) in Layers)
            {
                var names = studio.GetProperty("choices").GetProperty(key).GetProperty("enum");
                int selected = names.EnumerateArray().TakeWhile(n => n.ToString() != features.GetProperty(key).ToString()).Count();
                if (key == "palette") palette.SelectedIndex = selected;
                else layerPickers[key].SelectedIndex = selected;
            }
            seed.Value = design.GetProperty("seed").GetInt32();
            undo.IsEnabled = studio.GetProperty("undo").GetBoolean();
            redo.IsEnabled = studio.GetProperty("redo").GetBoolean();
            canvasTitle.Text = (studio.GetProperty("name").GetString() ?? "New design") +
                (studio.GetProperty("changed").GetBoolean() ? " *" : "");
        }
        finally { syncing = false; }
    }

    private async Task ChangeAsync(object command)
    {
        await edits.WaitAsync();
        renderProgress.Visibility = Visibility.Visible;
        try
        {
            studio = await CallAsync(command);
            SyncEditor();
            UpdateActivity();
            await DrawAsync(0, studio.GetProperty("view"));
        }
        catch
        {
            if (studio.ValueKind == JsonValueKind.Object) SyncEditor();
            throw;
        }
        finally
        {
            renderProgress.Visibility = Visibility.Collapsed;
            edits.Release();
        }
    }

    private static async Task<BitmapImage> DecodeAvatarAsync(JsonElement view)
    {
        using var memory = new InMemoryRandomAccessStream();
        using (var writer = new DataWriter(memory))
        {
            writer.WriteBytes(Convert.FromBase64String(view.GetProperty("png").ToString()));
            await writer.StoreAsync();
            writer.DetachStream();
        }
        memory.Seek(0);
        var bitmap = new BitmapImage();
        await bitmap.SetSourceAsync(memory);
        return bitmap;
    }

    private async Task DrawAsync(int page, JsonElement view)
    {
        int version = ++renderSequence[page];
        displayed[page] = default;
        BitmapImage bitmap;
        try { bitmap = await DecodeAvatarAsync(view); }
        catch (Exception error)
        {
            if (version != renderSequence[page]) return;
            portraits[page].Source = null;
            retryPreview[page].Visibility = Visibility.Visible;
            descriptions[page].Text = $"Could not display this design. {error.Message}";
            return;
        }
        if (version != renderSequence[page]) return;
        displayed[page] = view.GetProperty("design");
        retryPreview[page].Visibility = Visibility.Collapsed;
        var description = view.GetProperty("description").ToString();
        portraits[page].Source = bitmap;
        descriptions[page].Text = description;
        AutomationProperties.SetName(portraits[page], $"Robot preview: {description}");
    }

    private async Task ExportImageAsync()
    {
        if (exporting) return;
        await InitializeAsync();
        int page = hostIndex, pixels = side;
        int? id = galleryId;
        if (page == 2 && id == null) { Notify("Choose a saved design first."); return; }
        var expected = displayed[page];
        if (expected.ValueKind != JsonValueKind.Object || edits.CurrentCount == 0)
        {
            Notify("Wait for the selected design to appear before exporting.");
            return;
        }
        string source = page == 2 ? "gallery" : page == 1 && hasSuggestion ? "suggestion" : "studio";
        exporting = true;
        UpdateActivity();
        try
        {
            if (await SaveFileAsync($"Robot-{expected.GetProperty("seed")}-{pixels}", ".png") is not string path) return;
            await CallAsync(new { op = "export", source, id, expected, size = pixels, path });
            Notify($"Saved {pixels} × {pixels} PNG to {path}.", InfoBarSeverity.Success);
        }
        finally { exporting = false; UpdateActivity(); }
    }
}
