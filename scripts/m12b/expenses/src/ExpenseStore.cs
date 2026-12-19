using System.Globalization;
using Microsoft.Data.Sqlite;

namespace Expenses;

public sealed class ExpenseStore
{
    private readonly string connectionString;

    public ExpenseStore(string file)
    {
        connectionString = new SqliteConnectionStringBuilder { DataSource = file }.ToString();
        using var db = Open();
        using var seed = db.CreateCommand();
        seed.CommandText = """
            CREATE TABLE IF NOT EXISTS expenses (
              id INTEGER PRIMARY KEY, day TEXT NOT NULL, category TEXT NOT NULL,
              note TEXT NOT NULL, cents INTEGER NOT NULL);
            INSERT OR IGNORE INTO expenses VALUES
              (1, '2026-01-31', 'Travel', 'Bus', 275),
              (2, '2026-02-01', 'Food', 'Caffè, "Roma"', 145),
              (3, '2026-02-02', 'Travel', 'Train', 2450),
              (4, '2026-02-02', 'Food', 'Lunch', 1275),
              (5, '2026-02-03', 'Books', 'Atlas', 1920);
            """;
        seed.ExecuteNonQuery();
    }

    private SqliteConnection Open()
    {
        var db = new SqliteConnection(connectionString);
        db.Open();
        return db;
    }

    public List<Expense> List()
    {
        using var db = Open();
        using var query = db.CreateCommand();
        query.CommandText = "SELECT id, day, category, note, cents FROM expenses ORDER BY day, id";
        using var reader = query.ExecuteReader();
        var rows = new List<Expense>();
        while (reader.Read())
            rows.Add(new Expense(reader.GetInt32(0),
                DateOnly.ParseExact(reader.GetString(1), "yyyy-MM-dd", CultureInfo.InvariantCulture),
                reader.GetString(2), reader.GetString(3), reader.GetInt64(4)));
        return rows;
    }
}
