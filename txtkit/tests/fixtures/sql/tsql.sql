SELECT TOP 10 [c].[Name], [o].[Total], ISNULL([o].[Note], N'none') AS [Note]
FROM [dbo].[Customers] AS [c]
INNER JOIN [dbo].[Orders] AS [o] ON [o].[CustomerId] = [c].[Id]
WHERE [o].[Created] > DATEADD(day, -30, GETDATE())
ORDER BY [o].[Total] DESC;
