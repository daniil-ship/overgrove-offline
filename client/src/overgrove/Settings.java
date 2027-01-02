package overgrove;

import com.mojang.blaze3d.platform.InputConstants;
import java.util.List;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.components.EditBox;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.input.KeyEvent;
import net.minecraft.client.input.MouseButtonEvent;
import net.minecraft.network.chat.Component;

public final class Settings extends Screen {
    private static final int W = 240, H = 190, ROW = 19, ROWS = 6;
    public boolean waypoints;
    private int scroll, dragging = -1;
    private double grabX, grabY;
    private Overgrove.Point renaming, deleting;
    private EditBox name;

    public Settings() {
        super(Component.literal("Overgrove"));
    }

    private int left() {
        return (width - W) / 2;
    }

    private int top() {
        return (height - H) / 2;
    }

    private static boolean in(double mx, double my, int x, int y, int w, int h) {
        return mx >= x && mx < x + w && my >= y && my < y + h;
    }

    private double mouseX() {
        return minecraft.mouseHandler.getScaledXPos(minecraft.getWindow());
    }

    private double mouseY() {
        return minecraft.mouseHandler.getScaledYPos(minecraft.getWindow());
    }

    @Override
    public void extractBackground(GuiGraphicsExtractor g) {
        g.fill(0, 0, width, height, 0x60000000);
    }

    @Override
    public void extractRenderState(GuiGraphicsExtractor g) {
        int x = left(), y = top();
        double mx = mouseX(), my = mouseY();
        Overgrove.box(g, x, y, W, H, Overgrove.PANEL);
        g.text(font, "Overgrove", x + 12, y + 10, Overgrove.PINK);
        tab(g, "Features", x + 110, y + 6, !waypoints, mx, my);
        tab(g, "Waypoints", x + 172, y + 6, waypoints, mx, my);
        if (waypoints) list(g, x, y, mx, my);
        else features(g, x, y, mx, my);
        Overgrove.pieces(g, minecraft, true);
        super.extractRenderState(g);
    }

    private void tab(GuiGraphicsExtractor g, String s, int x, int y, boolean chosen, double mx, double my) {
        if (chosen || in(mx, my, x, y, 58, 16)) Overgrove.box(g, x, y, 58, 16, 0x30FFFFFF);
        g.text(font, s, x + (58 - font.width(s)) / 2, y + 4, chosen ? Overgrove.PINK : Overgrove.MUTED);
    }

    private void features(GuiGraphicsExtractor g, int x, int y, double mx, double my) {
        for (int i = 0; i < ROWS; i++) {
            int ry = y + 30 + i * ROW;
            if (in(mx, my, x + 6, ry, W - 12, ROW)) Overgrove.box(g, x + 6, ry, W - 12, ROW, 0x18FFFFFF);
            g.text(font, Overgrove.NAMES[i], x + 12, ry + 6, Overgrove.TEXT);
            boolean on = Overgrove.on[i];
            Overgrove.box(g, x + W - 36, ry + 4, 24, 11, on ? Overgrove.PINK : 0xFF3A3742);
            Overgrove.box(g, x + W - (on ? 23 : 34), ry + 6, 9, 7, on ? 0xFF1A1420 : Overgrove.MUTED);
        }
        g.text(font, "Drag the pieces to move them.", x + 12, y + 150, Overgrove.MUTED);
        g.text(font, "Escape saves.", x + 12, y + 162, Overgrove.MUTED);
        button(g, "Reset", x + W - 58, y + H - 24, 48, mx, my);
    }

    private void button(GuiGraphicsExtractor g, String s, int x, int y, int w, double mx, double my) {
        Overgrove.box(g, x, y, w, 16, in(mx, my, x, y, w, 16) ? 0x50FFFFFF : 0x28FFFFFF);
        g.text(font, s, x + (w - font.width(s)) / 2, y + 4, Overgrove.TEXT);
    }

    private void list(GuiGraphicsExtractor g, int x, int y, double mx, double my) {
        List<Overgrove.Point> points = Overgrove.here();
        if (points == null || points.isEmpty()) {
            g.text(font, "No waypoints here yet.", x + 12, y + 36, Overgrove.MUTED);
            g.text(font, "Close this and press the waypoint key.", x + 12, y + 48, Overgrove.MUTED);
            return;
        }
        scroll = Math.clamp(scroll, 0, Math.max(0, points.size() - ROWS));
        for (int i = scroll; i < Math.min(points.size(), scroll + ROWS); i++) {
            Overgrove.Point p = points.get(i);
            int ry = y + 30 + (i - scroll) * (ROW + 2);
            Overgrove.box(g, x + 10, ry + 4, 11, 11, Overgrove.COLORS[p.color]);
            if (p != renaming) g.text(font, font.plainSubstrByWidth(p.name, 118), x + 28, ry + 6, p.shown ? Overgrove.TEXT : Overgrove.MUTED);
            button(g, p.shown ? "Hide" : "Show", x + W - 88, ry + 2, 32, mx, my);
            button(g, p == deleting ? "Sure?" : "Delete", x + W - 52, ry + 2, 42, mx, my);
        }
        g.text(font, "Click a name or colour to change it.", x + 12, y + H - 16, Overgrove.MUTED);
    }

    private void stopRenaming() {
        if (renaming == null) return;
        if (!name.getValue().isBlank()) renaming.rename(name.getValue());
        removeWidget(name);
        renaming = null;
        Overgrove.savePoints();
    }

    @Override
    public boolean mouseClicked(MouseButtonEvent e, boolean again) {
        if (e.button() != InputConstants.MOUSE_BUTTON_LEFT) return super.mouseClicked(e, again);
        double mx = e.x(), my = e.y();
        int x = left(), y = top();
        // pieces are drawn over the panel, so they are picked up first
        for (int i = 0; i < 6; i++) {
            int w = Overgrove.size[i][0], h = Overgrove.size[i][1];
            if (!Overgrove.on[i] || w == 0) continue;
            int px = Math.round(Overgrove.at[i][0] * Math.max(0, width - w)), py = Math.round(Overgrove.at[i][1] * Math.max(0, height - h));
            if (in(mx, my, px, py, w, h)) {
                dragging = i;
                grabX = mx - px;
                grabY = my - py;
                return true;
            }
        }
        if (in(mx, my, x + 110, y + 6, 58, 16) || in(mx, my, x + 172, y + 6, 58, 16)) {
            stopRenaming();
            waypoints = mx >= x + 172;
            return true;
        }
        if (!waypoints) {
            for (int i = 0; i < ROWS; i++) {
                if (in(mx, my, x + 6, y + 30 + i * ROW, W - 12, ROW)) Overgrove.on[i] = !Overgrove.on[i];
            }
            if (in(mx, my, x + W - 58, y + H - 24, 48, 16)) Overgrove.defaults();
            return true;
        }
        List<Overgrove.Point> points = Overgrove.here();
        if (points == null) return true;
        if (renaming != null && name.isMouseOver(mx, my)) return super.mouseClicked(e, again);
        stopRenaming();
        Overgrove.Point armed = deleting;
        deleting = null;
        for (int i = scroll; i < Math.min(points.size(), scroll + ROWS); i++) {
            Overgrove.Point p = points.get(i);
            int ry = y + 30 + (i - scroll) * (ROW + 2);
            if (!in(mx, my, x + 6, ry, W - 12, ROW)) continue;
            if (mx < x + 24) {
                p.color = (p.color + 1) % Overgrove.COLORS.length;
            } else if (mx >= x + W - 52) {
                if (armed == p) points.remove(p);
                else deleting = p;
            } else if (mx >= x + W - 88) {
                p.shown = !p.shown;
            } else {
                renaming = p;
                name = new EditBox(font, x + 26, ry + 2, 122, 16, Component.literal("Name"));
                name.setMaxLength(32);
                name.setValue(p.name);
                addRenderableWidget(name);
                setFocused(name);
                return true;
            }
            Overgrove.savePoints();
            return true;
        }
        return true;
    }

    @Override
    public boolean mouseDragged(MouseButtonEvent e, double dx, double dy) {
        if (dragging < 0) return super.mouseDragged(e, dx, dy);
        int w = Math.max(1, width - Overgrove.size[dragging][0]), h = Math.max(1, height - Overgrove.size[dragging][1]);
        Overgrove.at[dragging][0] = Overgrove.share((float) (e.x() - grabX) / w);
        Overgrove.at[dragging][1] = Overgrove.share((float) (e.y() - grabY) / h);
        return true;
    }

    @Override
    public boolean mouseReleased(MouseButtonEvent e) {
        dragging = -1;
        return super.mouseReleased(e);
    }

    @Override
    public boolean mouseScrolled(double mx, double my, double sx, double sy) {
        stopRenaming();
        if (waypoints) scroll -= (int) Math.signum(sy);
        return true;
    }

    @Override
    public boolean keyPressed(KeyEvent e) {
        if (renaming != null && (e.key() == InputConstants.KEY_RETURN || e.key() == InputConstants.KEY_ESCAPE)) {
            stopRenaming();
            return true;
        }
        if (renaming == null && Overgrove.MENU_KEY.matches(e)) {
            onClose();
            return true;
        }
        return super.keyPressed(e);
    }

    @Override
    public void removed() {
        stopRenaming();
        Overgrove.save();
    }

    @Override
    public boolean isPauseScreen() {
        return false;
    }
}
