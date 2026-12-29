from prompty import load


def test_empty_env_default_is_used(tmp_path, monkeypatch):
    monkeypatch.delenv("PROMPTY_UNSET_VALUE", raising=False)
    path = tmp_path / "agent.prompty"
    path.write_text('---\nname: test\ndescription: "${env:PROMPTY_UNSET_VALUE:}"\n---\nsystem:\nhi\n')

    assert load(path).description == ""
