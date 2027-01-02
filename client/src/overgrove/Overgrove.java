package overgrove;

import com.google.gson.*;
import com.mojang.blaze3d.platform.InputConstants;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;
import net.minecraft.client.Camera;
import net.minecraft.client.KeyMapping;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.Font;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.multiplayer.ServerData;
import net.minecraft.client.player.LocalPlayer;
import net.minecraft.resources.Identifier;
import net.minecraft.world.level.storage.LevelResource;
import org.joml.Matrix4f;
import org.joml.Vector4f;

public final class Overgrove {
    public static final int PINK = 0xFFFFC0F5, TEXT = 0xFFF2F0F4, MUTED = 0xFFA29DAA, PANEL = 0xE8141318, BACK = 0x90101014, LIT = 0xD0FFC0F5;
    public static final int[] COLORS = {PINK, 0xFF8FD8FF, 0xFF9CEB9C, 0xFFFFD27A, 0xFFFF8F8F, 0xFFF2F0F4};
    public static final String[] NAMES = {"FPS", "Keys", "Coordinates", "Zoom", "Waypoints", "Friends"};
    public static final int FPS = 0, KEYS = 1, COORDS = 2, ZOOM = 3, WAYPOINTS = 4, FRIENDS = 5;

    public static final KeyMapping.Category CATEGORY = KeyMapping.Category.register(Identifier.fromNamespaceAndPath("overgrove", "overgrove"));
    public static final KeyMapping ZOOM_KEY = key("Overgrove zoom", InputConstants.KEY_C);
    public static final KeyMapping POINT_KEY = key("Overgrove add waypoint", InputConstants.KEY_B);
    public static final KeyMapping MENU_KEY = key("Overgrove settings", InputConstants.KEY_RSHIFT);

    private static KeyMapping key(String name, int code) {
        return new KeyMapping(name, InputConstants.Type.KEYBOARD, code, CATEGORY);
    }

    public static final boolean[] on = {true, true, true, true, true, true};
    /** Where each piece sits, as a share of the free room. Zoom and waypoints have no piece. */
    public static final float[][] at = new float[6][2];
    /** Size of each piece as last drawn. */
    public static final int[][] size = new int[6][2];

    static {
        defaults();
        load();
    }

    public static void defaults() {
        float[][] d = {{0.01f, 0.01f}, {0.01f, 0.86f}, {0.01f, 0.1f}, {0, 0}, {0, 0}, {0.99f, 0.01f}};
        for (int i = 0; i < 6; i++) {
            on[i] = true;
            at[i][0] = d[i][0];
            at[i][1] = d[i][1];
        }
    }

    // ---- files ----

    private static Path file(String name) {
        return Minecraft.getInstance().gameDirectory.toPath().resolve("config").resolve(name);
    }

    private static JsonObject read(String name, int max) {
        try {
            Path p = file(name);
            if (!Files.isRegularFile(p) || Files.size(p) > max) return null;
            return JsonParser.parseString(Files.readString(p)).getAsJsonObject();
        } catch (Exception | StackOverflowError e) {
            return null;
        }
    }

    private static void write(String name, JsonObject o) {
        try {
            Path p = file(name), part = file(name + ".part");
            Files.createDirectories(p.getParent());
            Files.writeString(part, new GsonBuilder().setPrettyPrinting().create().toJson(o), StandardCharsets.UTF_8);
            Files.move(part, p, StandardCopyOption.REPLACE_EXISTING);
        } catch (IOException e) {
            System.err.println("[overgrove] could not save " + name + ": " + e);
        }
    }

    private static void load() {
        JsonObject o = read("overgrove-client.json", 65536);
        if (o == null) return;
        for (int i = 0; i < 6; i++) {
            try {
                JsonObject f = o.getAsJsonObject(NAMES[i]);
                on[i] = f.get("on").getAsBoolean();
                at[i][0] = share(f.get("x").getAsFloat());
                at[i][1] = share(f.get("y").getAsFloat());
            } catch (Exception e) {
                // a missing or odd entry keeps its default
            }
        }
    }

    public static float share(float v) {
        return v >= 0 && v <= 1 ? v : v > 1 ? 1 : 0;
    }

    public static void save() {
        JsonObject o = new JsonObject();
        for (int i = 0; i < 6; i++) {
            JsonObject f = new JsonObject();
            f.addProperty("on", on[i]);
            f.addProperty("x", at[i][0]);
            f.addProperty("y", at[i][1]);
            o.add(NAMES[i], f);
        }
        write("overgrove-client.json", o);
    }

    // ---- waypoints ----

    public static final class Point {
        public String name = "";
        public int x, y, z, color;
        public boolean shown = true;
        private int metres = -1;
        private String label = "";

        public String label(int now) {
            if (now != metres) {
                metres = now;
                label = name + "  " + now + " m";
            }
            return label;
        }

        public void rename(String to) {
            name = clean(to, 32);
            metres = -1;
        }
    }

    private static Map<String, List<Point>> points;

    private static Map<String, List<Point>> all() {
        if (points != null) return points;
        points = new LinkedHashMap<>();
        JsonObject o = read("overgrove-waypoints.json", 1 << 20);
        if (o == null) return points;
        for (Map.Entry<String, JsonElement> world : o.entrySet()) {
            try {
                List<Point> list = new ArrayList<>();
                for (JsonElement e : world.getValue().getAsJsonArray()) {
                    JsonObject j = e.getAsJsonObject();
                    Point p = new Point();
                    p.rename(j.get("name").getAsString());
                    p.x = j.get("x").getAsInt();
                    p.y = j.get("y").getAsInt();
                    p.z = j.get("z").getAsInt();
                    p.color = Math.floorMod(j.get("color").getAsInt(), COLORS.length);
                    p.shown = j.get("shown").getAsBoolean();
                    if (list.size() < 200) list.add(p);
                }
                points.put(world.getKey(), list);
            } catch (Exception e) {
                // one broken world does not lose the others
            }
        }
        return points;
    }

    public static void savePoints() {
        JsonObject o = new JsonObject();
        all().forEach((world, list) -> {
            JsonArray a = new JsonArray();
            for (Point p : list) {
                JsonObject j = new JsonObject();
                j.addProperty("name", p.name);
                j.addProperty("x", p.x);
                j.addProperty("y", p.y);
                j.addProperty("z", p.z);
                j.addProperty("color", p.color);
                j.addProperty("shown", p.shown);
                a.add(j);
            }
            if (!a.isEmpty()) o.add(world, a);
        });
        write("overgrove-waypoints.json", o);
    }

    private static Object worldLevel;
    private static String worldKey;

    /** The waypoints of the world and dimension the player is in, or null outside a world. */
    public static List<Point> here() {
        Minecraft mc = Minecraft.getInstance();
        if (mc.level == null) return null;
        if (mc.level != worldLevel) {
            String where;
            if (mc.getSingleplayerServer() != null) {
                where = "world:" + mc.getSingleplayerServer().getWorldPath(LevelResource.ROOT).toAbsolutePath().normalize().getFileName();
            } else {
                ServerData s = mc.getCurrentServer();
                where = "server:" + (s == null ? "other" : s.ip.toLowerCase(Locale.ROOT));
            }
            worldKey = where + "|" + mc.level.dimension().identifier();
            worldLevel = mc.level;
        }
        return all().computeIfAbsent(worldKey, k -> new ArrayList<>());
    }

    // ---- friends ----

    private static final List<String> friends = new ArrayList<>();
    private static long friendsRead, friendsAt;

    static String clean(String s, int max) {
        StringBuilder b = new StringBuilder();
        for (int i = 0; i < s.length() && b.length() < max; i++) {
            char c = s.charAt(i);
            if (c == '\u00a7') i++;
            else if (c >= ' ' && !Character.isISOControl(c) && Character.getType(c) != Character.FORMAT) b.append(c);
        }
        return b.toString();
    }

    private static List<String> friends() {
        long now = System.currentTimeMillis();
        if (now - friendsRead >= 5000) {
            friendsRead = now;
            friends.clear();
            friendsAt = 0;
            JsonObject o = read("overgrove-friends.json", 65536);
            try {
                if (o != null) {
                    friendsAt = o.get("at").getAsLong();
                    int seen = 0;
                    for (JsonElement e : o.getAsJsonArray("friends")) {
                        if (++seen > 50) break;
                        JsonObject f = e.getAsJsonObject();
                        if (!f.get("online").getAsBoolean()) continue;
                        String name = clean(f.get("name").getAsString(), 24);
                        JsonElement p = f.get("playing");
                        String playing = p == null || p.isJsonNull() ? "" : clean(p.getAsString(), 32);
                        if (!name.isEmpty() && friends.size() < 10) friends.add(playing.isEmpty() ? name : name + " - " + playing);
                    }
                }
            } catch (Exception e) {
                friends.clear();
            }
        }
        if (now / 1000 - friendsAt > 300) return List.of();
        return friends;
    }

    // ---- zoom ----

    private static float strength = 3, factor = 1;
    private static long zoomAt;

    public static boolean zooming() {
        Minecraft mc = Minecraft.getInstance();
        return on[ZOOM] && mc.level != null && mc.gui.screen() == null && ZOOM_KEY.isDown();
    }

    /** Called once a frame with the camera's own field of view. */
    public static float zoomed(float fov) {
        long now = System.nanoTime();
        float dt = Math.min((now - zoomAt) / 1e9f, 0.1f);
        zoomAt = now;
        boolean z = zooming();
        if (!z) strength = 3;
        float target = z ? 1 / strength : 1;
        factor += (target - factor) * (1 - (float) Math.exp(-14 * dt));
        if (Math.abs(target - factor) < 0.001f) factor = target;
        return fov * factor;
    }

    public static float factor() {
        return factor;
    }

    public static void scroll(double by) {
        if (by != 0) strength = Math.clamp(strength * (by > 0 ? 1.2f : 1 / 1.2f), 1.5f, 12);
    }

    // ---- keys ----

    public static void tick() {
        Minecraft mc = Minecraft.getInstance();
        // an old world must not be kept in memory after leaving it
        if (mc.level == null) worldLevel = null;
        while (MENU_KEY.consumeClick()) if (mc.gui.screen() == null) mc.gui.setScreen(new Settings());
        while (POINT_KEY.consumeClick()) {
            if (on[WAYPOINTS] && mc.gui.screen() == null && mc.player != null) mc.gui.setScreen(new NewPoint());
        }
    }

    // ---- drawing ----

    private static int fps = -1, px, py, pz, facing = -1;
    private static String fpsText = "", coordText = "";
    private static final Matrix4f matrix = new Matrix4f();
    private static final Vector4f clip = new Vector4f();
    private static final String[] WAYS = {"South", "West", "North", "East"};
    private static boolean failed;

    public static void hud(GuiGraphicsExtractor g, boolean hidden) {
        Minecraft mc = Minecraft.getInstance();
        if (hidden || mc.player == null || mc.level == null || mc.debugEntries.isOverlayVisible() || mc.gui.screen() instanceof Settings) return;
        try {
            if (on[WAYPOINTS]) markers(g, mc);
            pieces(g, mc, false);
        } catch (Exception e) {
            if (!failed) System.err.println("[overgrove] drawing failed: " + e);
            failed = true;
        }
    }

    /** Draws the movable pieces; the settings screen also shows empty ones so they can be placed. */
    static void pieces(GuiGraphicsExtractor g, Minecraft mc, boolean editing) {
        Font font = mc.font;
        LocalPlayer p = mc.player;
        if (on[FPS]) {
            int now = mc.getFps();
            if (now != fps) {
                fps = now;
                fpsText = now + " FPS";
            }
            line(g, font, FPS, fpsText);
        }
        if (on[COORDS] && p != null && (editing || !mc.showOnlyReducedInfo())) {
            int x = p.getBlockX(), y = p.getBlockY(), z = p.getBlockZ();
            int f = Math.floorMod(Math.round(p.getYRot() / 90), 4);
            if (mc.showOnlyReducedInfo()) {
                line(g, font, COORDS, "Coordinates are off here");
            } else {
                if (x != px || y != py || z != pz || f != facing) {
                    px = x;
                    py = y;
                    pz = z;
                    facing = f;
                    coordText = x + "  " + y + "  " + z + "   " + WAYS[f];
                }
                line(g, font, COORDS, coordText);
            }
        }
        if (on[KEYS]) keys(g, mc);
        if (on[FRIENDS]) {
            List<String> list = friends();
            if (!list.isEmpty() || editing) {
                String title = list.isEmpty() ? "No friends online" : "Friends online";
                int w = font.width(title);
                for (int i = 0; i < list.size(); i++) w = Math.max(w, font.width(list.get(i)));
                int h = 14 + 10 * list.size();
                place(g, FRIENDS, w + 8, h);
                int x = x(g, FRIENDS), y = y(g, FRIENDS);
                box(g, x, y, w + 8, h, BACK);
                g.text(font, title, x + 4, y + 3, PINK);
                for (int i = 0; i < list.size(); i++) g.text(font, list.get(i), x + 4, y + 14 + 10 * i, TEXT);
            }
        }
    }

    private static void keys(GuiGraphicsExtractor g, Minecraft mc) {
        place(g, KEYS, 64, 70);
        int x = x(g, KEYS), y = y(g, KEYS);
        var o = mc.options;
        cap(g, mc.font, o.keyUp, x + 22, y, 20);
        cap(g, mc.font, o.keyLeft, x, y + 18, 20);
        cap(g, mc.font, o.keyDown, x + 22, y + 18, 20);
        cap(g, mc.font, o.keyRight, x + 44, y + 18, 20);
        cap(g, mc.font, o.keyAttack, x, y + 36, 31);
        cap(g, mc.font, o.keyUse, x + 33, y + 36, 31);
        cap(g, mc.font, o.keyJump, x, y + 54, 64);
    }

    private static final Map<String, String[]> capText = new HashMap<>();

    private static void cap(GuiGraphicsExtractor g, Font font, KeyMapping key, int x, int y, int w) {
        // keyed by the bound key, so a rebind or a language change makes a new entry
        String bound = key.saveString() + w;
        String[] text = capText.get(bound);
        if (text == null) {
            String s = key.getTranslatedKeyMessage().getString()
                .replace("Left Button", "LMB").replace("Right Button", "RMB").replace("Middle Button", "MMB");
            capText.put(bound, text = new String[] {font.plainSubstrByWidth(s, w - 2)});
        }
        boolean down = key.isDown();
        box(g, x, y, w, 16, down ? LIT : BACK);
        g.text(font, text[0], x + (w - font.width(text[0])) / 2, y + 4, down ? 0xFF1A1420 : TEXT, false);
    }

    private static void line(GuiGraphicsExtractor g, Font font, int piece, String s) {
        int w = font.width(s) + 8;
        place(g, piece, w, 14);
        int x = x(g, piece), y = y(g, piece);
        box(g, x, y, w, 14, BACK);
        g.text(font, s, x + 4, y + 3, TEXT);
    }

    private static void place(GuiGraphicsExtractor g, int piece, int w, int h) {
        size[piece][0] = w;
        size[piece][1] = h;
    }

    static int x(GuiGraphicsExtractor g, int piece) {
        return Math.round(at[piece][0] * Math.max(0, g.guiWidth() - size[piece][0]));
    }

    static int y(GuiGraphicsExtractor g, int piece) {
        return Math.round(at[piece][1] * Math.max(0, g.guiHeight() - size[piece][1]));
    }

    /** A flat box with its corner pixels left out, which reads as rounded. */
    static void box(GuiGraphicsExtractor g, int x, int y, int w, int h, int color) {
        g.fill(x + 1, y, x + w - 1, y + 1, color);
        g.fill(x, y + 1, x + w, y + h - 1, color);
        g.fill(x + 1, y + h - 1, x + w - 1, y + h, color);
    }

    private static void markers(GuiGraphicsExtractor g, Minecraft mc) {
        List<Point> list = here();
        if (list == null || list.isEmpty()) return;
        Camera camera = mc.gameRenderer.mainCamera();
        camera.getViewRotationProjectionMatrix(matrix);
        var eye = camera.position();
        int w = g.guiWidth(), h = g.guiHeight();
        for (int i = 0; i < list.size(); i++) {
            Point p = list.get(i);
            if (!p.shown) continue;
            float dx = (float) (p.x + 0.5 - eye.x), dy = (float) (p.y + 1 - eye.y), dz = (float) (p.z + 0.5 - eye.z);
            matrix.transform(clip.set(dx, dy, dz, 1));
            float ahead = Math.max(Math.abs(clip.w), 0.001f);
            float nx = clip.x / ahead, ny = clip.y / ahead;
            float out = Math.max(Math.abs(nx), Math.abs(ny));
            if (clip.w <= 0 && out < 0.001f) {
                ny = -1;
                out = 1;
            }
            if (clip.w <= 0 || out > 1) {
                nx /= out;
                ny /= out;
            }
            int sx = Math.clamp(Math.round((nx + 1) / 2 * w), 8, Math.max(8, w - 8));
            int sy = Math.clamp(Math.round((1 - ny) / 2 * h), 8, Math.max(8, h - 20));
            String label = p.label((int) Math.round(Math.sqrt(dx * dx + dy * dy + dz * dz)));
            int tw = mc.font.width(label);
            int tx = Math.clamp(sx - tw / 2, 3, Math.max(3, w - tw - 3));
            box(g, sx - 3, sy - 3, 6, 6, COLORS[p.color]);
            box(g, tx - 3, sy + 5, tw + 6, 12, BACK);
            g.text(mc.font, label, tx, sy + 7, TEXT);
        }
    }
}
