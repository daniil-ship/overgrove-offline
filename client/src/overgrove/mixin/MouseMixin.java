package overgrove.mixin;

import net.minecraft.client.MouseHandler;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfo;
import overgrove.Overgrove;

@Mixin(MouseHandler.class)
abstract class MouseMixin {
    @Shadow private double accumulatedDX;
    @Shadow private double accumulatedDY;

    @Inject(method = "turnPlayer", at = @At("HEAD"), require = 0)
    private void overgrove$slow(double time, CallbackInfo ci) {
        accumulatedDX *= Overgrove.factor();
        accumulatedDY *= Overgrove.factor();
    }

    @Inject(method = "onScroll", at = @At("HEAD"), cancellable = true, require = 0)
    private void overgrove$strength(long window, double x, double y, CallbackInfo ci) {
        if (Overgrove.zooming()) {
            Overgrove.scroll(y);
            ci.cancel();
        }
    }
}
