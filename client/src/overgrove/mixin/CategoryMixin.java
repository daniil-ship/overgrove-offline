package overgrove.mixin;

import net.minecraft.client.KeyMapping;
import net.minecraft.network.chat.Component;
import net.minecraft.resources.Identifier;
import org.spongepowered.asm.mixin.Mixin;
import org.spongepowered.asm.mixin.Shadow;
import org.spongepowered.asm.mixin.injection.At;
import org.spongepowered.asm.mixin.injection.Inject;
import org.spongepowered.asm.mixin.injection.callback.CallbackInfoReturnable;

// without fabric-api the game does not read a mod's language file
@Mixin(KeyMapping.Category.class)
abstract class CategoryMixin {
    @Shadow public abstract Identifier id();

    @Inject(method = "label", at = @At("HEAD"), cancellable = true, require = 0)
    private void overgrove$name(CallbackInfoReturnable<Component> cir) {
        if (id().getNamespace().equals("overgrove")) cir.setReturnValue(Component.literal("Overgrove"));
    }
}
