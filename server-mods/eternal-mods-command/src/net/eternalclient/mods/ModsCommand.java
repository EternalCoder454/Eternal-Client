package net.eternalclient.mods;

import java.net.URI;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.Optional;
import java.util.stream.Collectors;

import net.fabricmc.api.DedicatedServerModInitializer;
import net.fabricmc.fabric.api.command.v2.CommandRegistrationCallback;
import net.fabricmc.loader.api.FabricLoader;
import net.fabricmc.loader.api.ModContainer;
import net.fabricmc.loader.api.metadata.ModMetadata;
import net.fabricmc.loader.api.metadata.Person;
import net.minecraft.ChatFormatting;
import net.minecraft.commands.CommandSourceStack;
import net.minecraft.commands.Commands;
import net.minecraft.commands.arguments.StringArgument;
import net.minecraft.commands.suggestions.ServerOnlyCustomSuggestion;
import net.minecraft.network.chat.ClickEvent;
import net.minecraft.network.chat.Component;
import net.minecraft.network.chat.HoverEvent;
import net.minecraft.network.chat.MutableComponent;

/**
 * Eternal Client: {@code /mods}, Paper's {@code /plugins} for a Fabric
 * server. Lists the server's mods; hovering a name shows its version,
 * authors and description, and clicking it runs {@code /mods <id>} for the
 * full details with links (26.x checks arguments, so it uses the game's
 * {@code StringArgument} and a {@code ServerOnlyCustomSuggestion}, not
 * Brigadier's own). Libraries bundled inside other mods and the
 * game, Java and the loader themselves are left out.
 */
public final class ModsCommand implements DedicatedServerModInitializer {
    @Override
    public void onInitializeServer() {
        CommandRegistrationCallback.EVENT.register((dispatcher, context, selection) ->
            dispatcher.register(Commands.literal("mods")
                .executes(c -> list(c.getSource()))
                .then(Commands.argument("mod", StringArgument.word())
                    .suggests(((ServerOnlyCustomSuggestion) (server, c, b) -> {
                        String typed = b.getRemainingLowerCase();
                        for (ModContainer m : mods()) {
                            if (m.getMetadata().getId().startsWith(typed)) {
                                b.suggest(m.getMetadata().getId());
                            }
                        }
                        return b.buildFuture();
                    }).toBrigadier())
                    .executes(c -> details(c.getSource(),
                        StringArgument.getString(c, "mod"))))));
    }

    /** The mods worth listing: top level, not the game, Java or the loader. */
    private static List<ModContainer> mods() {
        return FabricLoader.getInstance().getAllMods().stream()
            .filter(m -> m.getContainingMod().isEmpty())
            .filter(m -> !"builtin".equals(m.getMetadata().getType()))
            .filter(m -> !m.getMetadata().getId().equals("fabricloader"))
            .sorted(Comparator.comparing(m -> m.getMetadata().getName().toLowerCase()))
            .collect(Collectors.toList());
    }

    private static int list(CommandSourceStack source) {
        List<ModContainer> mods = mods();
        MutableComponent line = Component.literal("Server Mods (" + mods.size() + "):")
            .withStyle(ChatFormatting.GOLD);
        MutableComponent names = Component.literal(" - ").withStyle(ChatFormatting.DARK_GRAY);
        for (int i = 0; i < mods.size(); i++) {
            ModMetadata m = mods.get(i).getMetadata();
            if (i > 0) {
                names.append(Component.literal(", ").withStyle(ChatFormatting.WHITE));
            }
            names.append(Component.literal(m.getName()).withStyle(s -> s
                .withColor(ChatFormatting.GREEN)
                .withHoverEvent(new HoverEvent.ShowText(summary(m)))
                .withClickEvent(new ClickEvent.RunCommand("/mods " + m.getId()))));
        }
        source.sendSuccess(() -> line, false);
        source.sendSuccess(() -> names, false);
        return mods.size();
    }

    /** What hovering a name shows. */
    private static Component summary(ModMetadata m) {
        MutableComponent text = Component.literal(m.getName()).withStyle(ChatFormatting.GREEN)
            .append(Component.literal(" " + m.getVersion().getFriendlyString())
                .withStyle(ChatFormatting.GRAY));
        String authors = authors(m);
        if (!authors.isEmpty()) {
            text.append(Component.literal("\nby " + authors).withStyle(ChatFormatting.GRAY));
        }
        if (!m.getDescription().isBlank()) {
            text.append(Component.literal("\n" + m.getDescription()).withStyle(ChatFormatting.WHITE));
        }
        text.append(Component.literal("\nClick for details").withStyle(ChatFormatting.DARK_GRAY,
            ChatFormatting.ITALIC));
        return text;
    }

    private static int details(CommandSourceStack source, String id) {
        Optional<ModContainer> found = FabricLoader.getInstance().getModContainer(id);
        if (found.isEmpty()) {
            source.sendFailure(Component.literal("No mod with the id " + id));
            return 0;
        }
        ModMetadata m = found.get().getMetadata();
        List<Component> lines = new ArrayList<>();
        lines.add(Component.literal(m.getName()).withStyle(ChatFormatting.GREEN, ChatFormatting.BOLD)
            .append(Component.literal(" " + m.getVersion().getFriendlyString())
                .withStyle(ChatFormatting.GRAY).withStyle(s -> s.withBold(false))));
        field(lines, "ID", m.getId());
        field(lines, "Authors", authors(m));
        field(lines, "Description", m.getDescription());
        field(lines, "License", String.join(", ", m.getLicense()));
        int bundled = found.get().getContainedMods().size();
        if (bundled > 0) {
            field(lines, "Bundles", bundled + (bundled == 1 ? " library" : " libraries"));
        }
        link(lines, "Website", m.getContact().get("homepage"));
        link(lines, "Source", m.getContact().get("sources"));
        link(lines, "Issues", m.getContact().get("issues"));
        for (Component l : lines) {
            source.sendSuccess(() -> l, false);
        }
        return 1;
    }

    private static void field(List<Component> lines, String name, String value) {
        if (value == null || value.isBlank()) {
            return;
        }
        lines.add(Component.literal(name + ": ").withStyle(ChatFormatting.GOLD)
            .append(Component.literal(value).withStyle(ChatFormatting.WHITE)));
    }

    private static void link(List<Component> lines, String name, Optional<String> url) {
        if (url.isEmpty() || !(url.get().startsWith("https://") || url.get().startsWith("http://"))) {
            return;
        }
        URI uri;
        try {
            uri = URI.create(url.get());
        } catch (IllegalArgumentException e) {
            return;
        }
        lines.add(Component.literal(name + ": ").withStyle(ChatFormatting.GOLD)
            .append(Component.literal(url.get()).withStyle(s -> s
                .withColor(ChatFormatting.AQUA)
                .withUnderlined(true)
                .withClickEvent(new ClickEvent.OpenUrl(uri))
                .withHoverEvent(new HoverEvent.ShowText(Component.literal("Open " + url.get()))))));
    }

    private static String authors(ModMetadata m) {
        return m.getAuthors().stream().map(Person::getName).collect(Collectors.joining(", "));
    }
}
