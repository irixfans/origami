namespace Origami.Logic;

/// <summary>One catalogue entry: a machine the core can create.</summary>
public sealed record Offering(string Id, string Engine, string Product, string Topology, int Nodes, int Cpus, bool RunsIrix = true, string Label = "", bool NeedsProm = false, string Family = "", string SearchTerms = "", string? ScreenNote = null, string ProductName = "", string Processor = "");

/// <summary>What a model's menus are set to; all null as the model is picked.</summary>
public sealed record ModelWanted(string? Processor = null, int? Cpus = null, string? Engine = null, string? Id = null);

public sealed record CpuChoice(int Cpus, string? Problem);

/// <summary>The core's configuration for a model and what each menu holds.</summary>
public sealed record ModelChoice(Offering Offering, string Line, string Spoken, IReadOnlyList<string> Processors, IReadOnlyList<CpuChoice> Cpus, IReadOnlyList<string> Engines, IReadOnlyList<Offering> Configurations);

public sealed record ReadyRefresh<T>(IReadOnlyList<T> Entries, bool Fetched);

/// <summary>What the New Machine sheet shows, matching the Linux app.</summary>
public static class NewMachine
{
    /// <summary>One entry per model, whichever of its configurations comes first.</summary>
    public static IReadOnlyList<Offering> Models(IReadOnlyList<Offering> offerings) => offerings.DistinctBy(o => o.Product).ToList();

    /// <summary>The models with a configuration that has every word.</summary>
    public static IEnumerable<Offering> Search(IReadOnlyList<Offering> offerings, string query)
    {
        var words = query.Split(' ', StringSplitOptions.RemoveEmptyEntries);
        var found = offerings.Where(o => words.All(word =>
            $"{o.ProductName} {o.Label} {o.Product} {o.Family} {o.SearchTerms}".Contains(word, StringComparison.OrdinalIgnoreCase)))
            .Select(o => o.Product).ToHashSet();
        return Models(offerings).Where(o => found.Contains(o.Product));
    }

    /// <summary>The Model menu's pick: the configuration with its own three values.</summary>
    public static ModelWanted Wanted(Offering o) => new(o.Processor, o.Cpus, o.Engine, o.Id);

    /// <summary>The Model menu's words; the engine only tells apart a model that has two.</summary>
    public static string ConfigurationLabel(Offering o, IReadOnlyList<Offering> configurations, Func<string, string> engineName) =>
        configurations.Any(c => c.Engine != o.Engine) ? $"{o.Label}, {engineName(o.Engine)}" : o.Label;

    /// <summary>Create is offered once the name has something besides spaces and a PROM the model needs is picked; the core rejects the rest.</summary>
    public static bool CanCreate(string name, bool selected, bool needsProm = false, string? prom = null) =>
        selected && name.Trim().Length > 0 && (!needsProm || prom is not null);
}
