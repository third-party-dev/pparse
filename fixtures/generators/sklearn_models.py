"""Small scikit-learn models of several parts, and what scikit-learn says about them: ``python sklearn_models.py DIRECTORY`` writes
sklearn/{columns,union,boosted-*,hist-*}.pkl and parts.json. Needs scikit-learn (made with 1.10.0), which nothing else here imports."""

import json
import os
import pickle
import sys

import numpy as np
import sklearn
from sklearn.compose import ColumnTransformer
from sklearn.decomposition import PCA
from sklearn.ensemble import GradientBoostingClassifier, GradientBoostingRegressor, HistGradientBoostingClassifier, HistGradientBoostingRegressor
from sklearn.impute import SimpleImputer
from sklearn.linear_model import LinearRegression, LogisticRegression
from sklearn.pipeline import FeatureUnion, Pipeline
from sklearn.preprocessing import MinMaxScaler, OneHotEncoder, StandardScaler

x = np.arange(48, dtype=np.float64).reshape(12, 4) ** 1.5 % 7
x[:, 3] = np.arange(12) % 3
two, three, y = (np.arange(12) % 3 == 0) * 1, np.array([0, 1, 2, 0, 0, 1] * 2), x[:, 0] * 2 - x[:, 1]


def columns():
    numbers = Pipeline([("fill", SimpleImputer()), ("scale", StandardScaler())])
    parts = ColumnTransformer([("numbers", numbers, [0, 2]), ("kinds", OneHotEncoder(), [3]), ("unused", "drop", [])], remainder="passthrough")
    return Pipeline([("prepare", parts), ("clf", LogisticRegression())]).fit(x, two)


def union():
    both = FeatureUnion([("small", MinMaxScaler()), ("parts", PCA(2)), ("same", "passthrough")])
    return Pipeline([("both", both), ("fit", LinearRegression())]).fit(x, y)


def base(m, raw):
    """What the model starts from, before the first tree."""
    return [float(v) for v in np.ravel(raw(m))]


def sums(m):
    """The start and the trees, before the link: for each row of x, the number of each class (or the one)."""
    said = m.decision_function(x) if hasattr(m, "decision_function") else m.predict(x)
    return [[float(v) for v in np.ravel(row)] for row in said]


def main(directory):
    out = os.path.join(directory, "sklearn")
    boost = {"n_estimators": 2, "max_depth": 2, "learning_rate": 0.25, "random_state": 0}
    hist = {"max_iter": 2, "max_leaf_nodes": 3, "min_samples_leaf": 2, "learning_rate": 0.25, "random_state": 0, "early_stopping": False}
    models = {
        "columns": columns(),
        "union": union(),
        "boosted-two": GradientBoostingClassifier(**boost).fit(x, two),
        "boosted-three": GradientBoostingClassifier(**boost).fit(x, three),
        "boosted-number": GradientBoostingRegressor(**boost).fit(x, y),
        "boosted-zero": GradientBoostingRegressor(init="zero", **boost).fit(x, y),
        "hist-three": HistGradientBoostingClassifier(**hist).fit(x, three),
        "hist-number": HistGradientBoostingRegressor(**hist).fit(x, y),
    }
    said = {"sklearn": sklearn.__version__, "x": x.tolist(), "models": {}}
    for name, m in models.items():
        with open(os.path.join(out, name + ".pkl"), "wb") as f:
            pickle.dump(m, f, protocol=5)
        e = said["models"][name] = {}
        if name.startswith("boosted"):
            e["base_values"] = base(m, lambda m: m._raw_predict_init(x[:1].astype(np.float32)))
            e["trees"] = int(m.estimators_.size)
            e["sums"] = sums(m)
        elif name.startswith("hist"):
            e["base_values"] = base(m, lambda m: m._baseline_prediction)
            e["trees"] = sum(len(p) for p in m._predictors)
            e["sums"] = sums(m)
        elif name == "columns":
            e["columns"] = {n: [int(i) for i in c] for n, _, c in m[0].transformers_ if len(c)}
            e["width"] = {n: s.stop - s.start for n, s in m[0].output_indices_.items()}
    with open(os.path.join(out, "parts.json"), "w") as f:
        f.write(json.dumps(said) + "\n")


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), ".."))
