var (contract, digest) = CatalogContract.Read();
var database = Environment.GetEnvironmentVariable("M5_CATALOG_DB")
    ?? throw new InvalidOperationException("Set M5_CATALOG_DB to a fixture database");
var addressFile = Environment.GetEnvironmentVariable("M5_ADDRESS_FILE")
    ?? throw new InvalidOperationException("Set M5_ADDRESS_FILE to an isolated output file");
var builder = WebApplication.CreateBuilder(args);
var app = builder.Build();

app.MapGet(contract.Route, (HttpContext context) =>
{
    context.Response.Headers[contract.DigestHeader] = digest;
    var items = Catalog.Read(database);
    return Results.Ok(items);
});

await app.StartAsync();
File.WriteAllText(addressFile, app.Urls.Single());
await app.WaitForShutdownAsync();
