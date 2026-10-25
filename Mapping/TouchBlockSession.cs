namespace InputDeviceInterceptor.Mapping;

/// <summary>Applies saved preferences for connected devices without clearing them when the app exits.</summary>
public sealed class TouchBlockSession(
    TouchBlockState state,
    Func<IReadOnlyList<string>, bool, Task<bool>> hide,
    Func<IReadOnlyList<string>, bool, Task<bool>> unhide,
    Func<bool?> cloakState)
{
    readonly HashSet<string> _applied = new(StringComparer.OrdinalIgnoreCase);

    public bool IsApplied(BlockedCollection entry) => _applied.Contains(entry.InstanceId);

    public void Forget(IEnumerable<BlockedCollection> entries) =>
        _applied.ExceptWith(entries.Select(e => e.InstanceId));

    // Callers serialize driver changes with manual block/allow operations.
    public async Task<bool> ApplyAsync(IReadOnlyList<BlockedCollection> connected)
    {
        _applied.IntersectWith(connected.Select(e => e.InstanceId));
        var pending = connected.Where(e => !IsApplied(e)).Select(e => e.InstanceId).Distinct(StringComparer.OrdinalIgnoreCase).ToList();
        if (pending.Count == 0)
            return true;

        if (cloakState() is not bool cloakOn)
            return false;
        bool enableCloak = !cloakOn;
        if (!await hide(pending, enableCloak))
            return false;
        state.CloakEnabledByApp |= enableCloak;
        _applied.UnionWith(pending);
        return true;
    }

    public async Task<bool> RestoreAsync(IReadOnlyList<BlockedCollection> connected)
    {
        if (connected.Count == 0)
            return true;
        if (!await unhide(connected.Select(e => e.InstanceId).Distinct(StringComparer.OrdinalIgnoreCase).ToList(), state.CloakEnabledByApp))
            return false;
        state.CloakEnabledByApp = false;
        Forget(connected);
        return true;
    }
}
