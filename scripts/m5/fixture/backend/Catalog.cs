using System.Runtime.InteropServices;

sealed record Item(string Id, bool InStock);

static class Catalog
{
    internal static List<Item> Read(string path)
    {
        int status = Open(path, out var database, 1, IntPtr.Zero);
        try
        {
            Check(status, 0, "open");
            status = Prepare(database, "SELECT id, in_stock FROM catalog ORDER BY id", -1, out var statement, IntPtr.Zero);
            try
            {
                Check(status, 0, "prepare");
                var items = new List<Item>();
                while ((status = Step(statement)) == 100)
                {
                    var id = Marshal.PtrToStringUTF8(ColumnText(statement, 0))
                        ?? throw new InvalidDataException("The catalog ID is missing");
                    items.Add(new Item(id, ColumnInt(statement, 1) != 0));
                }
                Check(status, 101, "step");
                return items;
            }
            finally
            {
                FinalizeStatement(statement);
            }
        }
        finally
        {
            Close(database);
        }
    }

    private static void Check(int status, int expected, string operation)
    {
        if (status != expected)
            throw new InvalidOperationException($"SQLite {operation} failed with code {status}");
    }

    // Use the Linux runtime library so the fixture restores without NuGet packages.
    private const string Sqlite = "libsqlite3.so.0";

    [DllImport(Sqlite, EntryPoint = "sqlite3_open_v2")]
    private static extern int Open([MarshalAs(UnmanagedType.LPUTF8Str)] string path, out IntPtr database,
        int flags, IntPtr virtualFileSystem);

    [DllImport(Sqlite, EntryPoint = "sqlite3_prepare_v2")]
    private static extern int Prepare(IntPtr database, [MarshalAs(UnmanagedType.LPUTF8Str)] string query,
        int length, out IntPtr statement, IntPtr tail);

    [DllImport(Sqlite, EntryPoint = "sqlite3_step")]
    private static extern int Step(IntPtr statement);

    [DllImport(Sqlite, EntryPoint = "sqlite3_column_text")]
    private static extern IntPtr ColumnText(IntPtr statement, int index);

    [DllImport(Sqlite, EntryPoint = "sqlite3_column_int")]
    private static extern int ColumnInt(IntPtr statement, int index);

    [DllImport(Sqlite, EntryPoint = "sqlite3_finalize")]
    private static extern int FinalizeStatement(IntPtr statement);

    [DllImport(Sqlite, EntryPoint = "sqlite3_close")]
    private static extern int Close(IntPtr database);
}
