namespace Expenses;

public record Expense(int Id, DateOnly Date, string Category, string Note, long Cents);

public record Report(IReadOnlyList<Expense> Items, long TotalCents)
{
    public static Report Create(IReadOnlyList<Expense> items) =>
        new(items, items.Sum(item => item.Cents));
}
