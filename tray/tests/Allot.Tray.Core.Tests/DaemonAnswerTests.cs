using System.Net;

using Allot.Tray.Core.Contract;
using Allot.Tray.Core.Daemon;
using Allot.Tray.Core.Tests.Support;

namespace Allot.Tray.Core.Tests;

/// <summary>
/// <c>POST /leases/{id}/answer</c> through <see cref="DaemonClient"/>: the request carries the
/// answer and the token only, and allotd's reasons for refusing come back as they are said.
/// </summary>
[TestClass]
public sealed class DaemonAnswerTests
{
    public TestContext TestContext { get; set; } = null!;

    [TestMethod]
    public async Task AnswerPostsOnlyTheAnswerToTheLeaseWithTheToken()
    {
        using var directory = new TempDirectory();
        HttpMethod? method = null;
        string? body = null;
        string? query = null;
        var handler = new FakeHttpHandler(request =>
        {
            method = request.Method;
            body = FakeHttpHandler.BodyOf(request);
            query = request.RequestUri?.Query;
            return FakeHttpHandler.Json(Fixtures.Read("answer-response-more.json"));
        });
        using var client = DaemonClientTests.Client(directory, handler, "secret");

        _ = await client.AnswerAsync(42, ResizeAnswer.Keep, TestContext.CancellationToken);

        Assert.AreEqual(new SeenRequest("/leases/42/answer", "secret"), handler.Seen.Single());
        Assert.AreEqual(HttpMethod.Post, method);
        Assert.AreEqual("""{"answer":"keep"}""", body);
        Assert.AreEqual("", query);
    }

    [TestMethod]
    [DataRow(ResizeAnswer.More, "more")]
    [DataRow(ResizeAnswer.Keep, "keep")]
    [DataRow(ResizeAnswer.Pin, "pin")]
    public async Task EveryAnswerIsSentByItsWireName(ResizeAnswer answer, string name)
    {
        using var directory = new TempDirectory();
        string? body = null;
        var handler = new FakeHttpHandler(request =>
        {
            body = FakeHttpHandler.BodyOf(request);
            return FakeHttpHandler.Json(Fixtures.Read("answer-response-pin.json"));
        });
        using var client = DaemonClientTests.Client(directory, handler, "secret");

        _ = await client.AnswerAsync(42, answer, TestContext.CancellationToken);

        Assert.AreEqual($$"""{"answer":"{{name}}"}""", body);
    }

    [TestMethod]
    public async Task AnAnswerThatWentThroughCarriesTheLeasesSize()
    {
        var result = await Answering(
            FakeHttpHandler.Json(Fixtures.Read("answer-response-more.json")));

        Assert.AreEqual(new AnswerResult(true, "", 10, 8192), result);
    }

    [TestMethod]
    [DataRow(HttpStatusCode.Conflict)]
    [DataRow(HttpStatusCode.Forbidden)]
    [DataRow(HttpStatusCode.NotFound)]
    [DataRow(HttpStatusCode.UnprocessableEntity)]
    public async Task ARefusalGivesTheBodyAsTheReason(HttpStatusCode status)
    {
        const string why = "lease 42 already holds 8 cores; ask for more than that";

        var result = await Answering(new HttpResponseMessage(status)
        {
            Content = new StringContent(why),
        });

        Assert.AreEqual(AnswerResult.Refused(why), result);
    }

    [TestMethod]
    [DataRow(HttpStatusCode.NotFound, "the job no longer exists")]
    [DataRow(HttpStatusCode.ServiceUnavailable, "the service has just started; try again")]
    [DataRow(HttpStatusCode.InternalServerError, "the service answered 500")]
    public async Task WithoutABodyTheStatusSaysWhatHappened(HttpStatusCode status, string reason)
    {
        var result = await Answering(FakeHttpHandler.Status(status));

        Assert.AreEqual(AnswerResult.Refused(reason), result);
    }

    [TestMethod]
    public async Task NoServiceIsARefusal()
    {
        using var directory = new TempDirectory();
        var handler = new FakeHttpHandler(_ => throw FakeHttpHandler.Refused());
        using var client = DaemonClientTests.Client(directory, handler, "secret");

        var result = await client.AnswerAsync(42, ResizeAnswer.Keep, TestContext.CancellationToken);

        Assert.AreEqual(AnswerResult.Refused("the service is not running"), result);
    }

    [TestMethod]
    public async Task WithoutATokenNothingIsSent()
    {
        using var directory = new TempDirectory();
        var handler = new FakeHttpHandler(_ => FakeHttpHandler.Status(HttpStatusCode.OK));
        using var client = DaemonClientTests.Client(directory, handler, token: null);

        var result = await client.AnswerAsync(42, ResizeAnswer.Keep, TestContext.CancellationToken);

        Assert.IsFalse(result.Answered);
        Assert.IsEmpty(handler.Seen);
    }

    [TestMethod]
    public async Task AnUnreadableAnswerIsARefusal()
    {
        var result = await Answering(FakeHttpHandler.Json("""{"resize":null}"""));

        Assert.AreEqual(AnswerResult.Refused("the service's answer could not be read"), result);
    }

    private async Task<AnswerResult> Answering(HttpResponseMessage response)
    {
        using var directory = new TempDirectory();
        var handler = new FakeHttpHandler(_ => response);
        using var client = DaemonClientTests.Client(directory, handler, "secret");

        return await client.AnswerAsync(42, ResizeAnswer.Keep, TestContext.CancellationToken);
    }
}
