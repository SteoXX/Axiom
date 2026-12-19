# Field notes

A local expense viewer for synthetic data. Use the .NET 10 SDK and Python 3.
Run `dotnet run --project src` and open the printed loopback address.
The app creates a SQLite database at first start. Set `EXPENSE_DB` to choose another file.
Amounts are always integer cents. Run `python3 -B check.py` from the repository root.
Keep the existing history and homepage contract stable.
