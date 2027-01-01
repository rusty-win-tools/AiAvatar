using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private readonly TextBox filter = new() { PlaceholderText = "Search by name, palette or seed" };
    private readonly ListView gallery = new() { MaxHeight = 380, SelectionMode = ListViewSelectionMode.Single };
    private readonly TextBlock galleryCount = Note("");
    private readonly TextBlock galleryName = Heading("");
    private readonly Border galleryCanvas = new() { Visibility = Visibility.Collapsed };
    private readonly Button restoreDesign = new() { Visibility = Visibility.Collapsed };
    private readonly Border emptyGallery = new();
    private int? galleryId;
    private bool populating;

    private FrameworkElement GalleryPage()
    {
        AutomationProperties.SetName(filter, "Search saved designs (Ctrl+F)");
        AutomationProperties.SetName(gallery, "Saved designs");
        gallery.SelectionChanged += async (_, _) =>
        {
            if (!populating) await GuardAsync(SelectSavedAsync);
        };
        filter.TextChanged += async (_, _) =>
        {
            if (!populating && startup?.IsCompletedSuccessfully == true) await GuardAsync(FilterAsync);
        };
        galleryName.TextWrapping = TextWrapping.Wrap;
        galleryCanvas.Child = Card(Stack(galleryName, Canvas(2), RustyUi.Toolbar(
            ActionButton("Open in Studio", OpenDesignAsync, true), ActionButton("Delete", DeleteDesignAsync))));
        var clear = IconButton("\uE711", "Clear search");
        clear.Click += (_, _) => { filter.Text = ""; filter.Focus(FocusState.Keyboard); };
        restoreDesign.Click += async (_, _) => await GuardAsync(RestoreDesignAsync);
        var browser = Stack(Card(Stack(Row(new Grid(), filter, clear), galleryCount, restoreDesign, gallery)),
            Note(@"Only the name, layers and seed are saved under %LOCALAPPDATA%\Rusty\AiAvatar.WinUI. Opening a design resets Studio history."));
        return Artboard(2, new Border { Child = Stack(emptyGallery, galleryCanvas) }, browser);
    }

    private async Task SaveDesignAsync()
    {
        if (hostDialog || hostClosing) return;
        await InitializeAsync();
        if (hostDialog || edits.CurrentCount == 0) { Notify("Wait for the current edit to finish."); return; }
        string? previous = studio.GetProperty("name").GetString();
        bool existing = previous != null;
        var name = new TextBox
        {
            Header = "Design name", MaxLength = 48, Text = previous ?? $"Robot {seed.Value:0}", PlaceholderText = "A unique name"
        };
        name.Loaded += (_, _) => { name.Focus(FocusState.Programmatic); name.SelectAll(); };
        var errorBar = new InfoBar { Severity = InfoBarSeverity.Error, IsClosable = false };
        var dialog = new ContentDialog
        {
            XamlRoot = Root.XamlRoot, RequestedTheme = Root.RequestedTheme, Title = "Save editable design",
            Content = Stack(errorBar, name, Note(existing
                ? "Update replaces your saved design. To keep both, give your copy a new name and choose Save as new."
                : "Your name, seed and seven layers will be saved locally. The prompt and PNG are not stored.")),
            PrimaryButtonText = existing ? "Update design" : "Save design",
            SecondaryButtonText = existing ? "Save as new" : "", CloseButtonText = "Cancel",
            DefaultButton = existing ? ContentDialogButton.Close : ContentDialogButton.Primary
        };
        async Task SaveAsync(ContentDialogButtonClickEventArgs args, bool update)
        {
            var hold = args.GetDeferral();
            try { await ChangeAsync(new { op = "save", name = name.Text, update }); }
            catch (Exception error)
            {
                args.Cancel = true;
                errorBar.Message = error.Message;
                errorBar.IsOpen = true;
                name.Focus(FocusState.Programmatic);
            }
            finally { hold.Complete(); }
        }
        dialog.PrimaryButtonClick += async (_, args) => await SaveAsync(args, existing);
        dialog.SecondaryButtonClick += async (_, args) => await SaveAsync(args, false);
        ContentDialogResult choice;
        hostDialog = true;
        try { choice = await dialog.ShowAsync(); }
        finally { hostDialog = false; }
        if (choice == ContentDialogResult.None) return;
        galleryId = studio.GetProperty("id").GetInt32();
        populating = true;
        filter.Text = "";
        populating = false;
        Notify("Saved editable layers in Saved designs.", InfoBarSeverity.Success);
    }

    private async Task ShowGalleryAsync()
    {
        await InitializeAsync();
        await FilterAsync();
    }

    private async Task FilterAsync()
    {
        var entries = studio.GetProperty("entries");
        var deleted = studio.GetProperty("removed");
        restoreDesign.Visibility = ShowIf(deleted.ValueKind == JsonValueKind.Object);
        if (deleted.ValueKind == JsonValueKind.Object)
            restoreDesign.Content = Note($"Undo deletion · {deleted.GetProperty("name")}");
        string query = filter.Text.Trim();
        populating = true;
        try
        {
            gallery.Items.Clear();
            int selected = 0;
            foreach (var entry in entries.EnumerateArray())
            {
                string name = entry.GetProperty("name").ToString();
                string description = entry.GetProperty("description").ToString();
                if (!$"{name} {description}".Contains(query, StringComparison.OrdinalIgnoreCase)) continue;
                int id = entry.GetProperty("id").GetInt32();
                if (id == galleryId) selected = gallery.Items.Count;
                var title = Label(name);
                title.TextWrapping = TextWrapping.Wrap;
                title.TextTrimming = TextTrimming.None;
                var tile = Stack(title, Note(description));
                tile.Spacing = 3;
                var item = new ListViewItem { Content = tile, Tag = id, Style = StyleFor("ResultItem") };
                AutomationProperties.SetName(item, $"{name}, {description}");
                gallery.Items.Add(item);
            }
            galleryCount.Text = $"{gallery.Items.Count} shown  ·  {entries.GetArrayLength()} of 120 saved";
            gallery.Visibility = ShowIf(gallery.Items.Count > 0);
            if (gallery.Items.Count != 0)
            {
                gallery.SelectedIndex = selected;
                gallery.ScrollIntoView(gallery.SelectedItem);
            }
        }
        finally { populating = false; }
        await SelectSavedAsync();
    }

    private async Task SelectSavedAsync()
    {
        ++renderSequence[2];
        displayed[2] = default;
        galleryCanvas.Visibility = Visibility.Collapsed;
        emptyGallery.Visibility = Visibility.Visible;
        if (gallery.SelectedItem is not ListViewItem { Tag: int id })
        {
            galleryId = null;
            emptyGallery.Child = studio.GetProperty("entries").GetArrayLength() == 0
                ? RustyUi.Empty("\uE8B9", "No saved designs", "Choose Save design in Studio to keep the seed and editable layers.")
                : RustyUi.Empty("\uE721", "No matching designs", "Try a different name, palette or seed, or clear the search.");
            return;
        }
        galleryId = id;
        emptyGallery.Child = Note("Drawing saved design…");
        JsonElement view;
        try { view = await CallAsync(new { op = "preview", source = "gallery", id }); }
        catch
        {
            if (galleryId == id)
                emptyGallery.Child = Stack(RustyUi.Empty("\uE7BA", "Couldn’t load the design", "Check the error and retry the preview."),
                    ActionButton("Retry preview", SelectSavedAsync));
            throw;
        }
        if (galleryId != id) return;
        await DrawAsync(2, view);
        if (galleryId != id) return;
        galleryName.Text = studio.GetProperty("entries").EnumerateArray().First(e => e.GetProperty("id").GetInt32() == id)
            .GetProperty("name").ToString();
        emptyGallery.Visibility = Visibility.Collapsed;
        galleryCanvas.Visibility = Visibility.Visible;
    }

    private async Task OpenDesignAsync()
    {
        if (galleryId is not int id) return;
        bool dirty = studio.GetProperty("changed").GetBoolean();
        bool discard = dirty || studio.GetProperty("undo").GetBoolean() || studio.GetProperty("redo").GetBoolean();
        if (discard && !await ReviewDiscardAsync(dirty ? "Replace unsaved edits?" : "Reset Studio history?",
            (dirty ? "Unsaved Studio edits will be discarded. " : "") + "Opening this design resets undo and redo history.",
            dirty ? "Discard & open" : "Reset & open")) return;
        await ChangeAsync(new { op = "open", id, discard });
        GoTo(0);
    }

    private async Task DeleteDesignAsync()
    {
        if (galleryId is not int id || !await ConfirmAsync("Delete saved design?",
            $"Delete “{galleryName.Text}” from this device? Undo is available until you save, delete another design or close Avatar. Exported PNGs are not affected.", "Delete design")) return;
        await ChangeAsync(new { op = "delete", id });
        await FilterAsync();
        Notify("Removed saved design.");
    }

    private async Task RestoreDesignAsync()
    {
        var removed = studio.GetProperty("removed");
        if (removed.ValueKind != JsonValueKind.Object || edits.CurrentCount == 0) return;
        int id = removed.GetProperty("id").GetInt32();
        await ChangeAsync(new { op = "restore", id });
        galleryId = id;
        populating = true;
        filter.Text = "";
        populating = false;
        await FilterAsync();
        Notify("Design restored. Current Studio edits are unchanged.", InfoBarSeverity.Success);
    }
}
