using Expenses;

var builder = WebApplication.CreateBuilder(args);
var app = builder.Build();
var store = new ExpenseStore(builder.Configuration["EXPENSE_DB"] ?? "expenses.db");
app.UseDefaultFiles();
app.UseStaticFiles();
app.MapGet("/health", () => Results.Ok(new { status = "ready" }));
app.MapGet("/api/expenses", () => Report.Create(store.List()));
app.Run();
