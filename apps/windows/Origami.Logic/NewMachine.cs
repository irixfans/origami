namespace Origami.Logic;

/// <summary>One catalogue entry: a machine the core can create.</summary>
public sealed record Offering(string Id, string Engine, string Product, string Topology, int Nodes, int Cpus, bool RunsIrix = true, string Label = "", bool NeedsProm = false, string Family = "", string SearchTerms = "");

public sealed record ReadyRefresh<T>(IReadOnlyList<T> Entries, bool Fetched);

public sealed record MachinePick(string Offering, string Engine, string Title, string Detail, ReadyDisk Disk);

/// <summary>What the New Machine sheet shows, matching the Linux app.</summary>
public static class NewMachine
{
    public static string Label(Offering o) => o.Label;

    /// <summary>One entry per offering ID: two engines may list the same machine.</summary>
    public static IReadOnlyList<Offering> Models(IReadOnlyList<Offering> offerings) => offerings.DistinctBy(o => o.Id).ToList();

    public static IEnumerable<Offering> Search(IEnumerable<Offering> models, string query)
    {
        var words = query.Split(' ', StringSplitOptions.RemoveEmptyEntries);
        return models.Where(o => words.All(word =>
            $"{o.Label} {o.Product} {o.Family} {o.SearchTerms}".Contains(word, StringComparison.OrdinalIgnoreCase)));
    }

    public static bool Matches(MachinePick pick, Offering offering) =>
        pick.Offering == offering.Id && pick.Engine == offering.Engine && !offering.NeedsProm && pick.Disk.Name.Length > 0;

    /// <summary>The engines that offer <paramref name="id"/>, in catalogue order.</summary>
    public static IReadOnlyList<string> EnginesFor(IReadOnlyList<Offering> offerings, string id) =>
        offerings.Where(o => o.Id == id).Select(o => o.Engine).Distinct().ToList();

    /// <summary>Whether <paramref name="id"/> on <paramref name="engine"/> needs a boot PROM file the person has.</summary>
    public static bool NeedsProm(IReadOnlyList<Offering> offerings, string id, string engine) =>
        offerings.Any(o => o.Id == id && o.Engine == engine && o.NeedsProm);

    /// <summary>Create is offered once the name has something besides spaces and a PROM the model needs is picked; the core rejects the rest.</summary>
    public static bool CanCreate(string name, int selected, bool needsProm = false, string? prom = null) =>
        selected >= 0 && name.Trim().Length > 0 && (!needsProm || prom is not null);
}
